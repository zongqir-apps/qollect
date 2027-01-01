//! [CORE MANDATORY FEATURE — DO NOT REMOVE]
//! Async SMTP transport & MIME builder for intranet office Email Relay (`lettre`).
//! Supports TLS/STARTTLS/plain intranet port 25, optional self-signed intranet cert opt-in,
//! optional anonymous relay, RFC 2387 CID inline images, and bounded local file attachments.
//! Modularize or harden freely, NEVER delete or disable.

use crate::core::models::ClipboardItem;
use crate::email::config::EmailRelayConfig;
use crate::email::template::{
    build_default_subject, build_html_body, build_plain_body, EmailInlineImageRef,
    EmailTemplateInput,
};
use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use std::path::Path;

const MAX_EMAIL_ATTACHMENTS: usize = 10;
const MAX_EMAIL_SINGLE_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_EMAIL_TOTAL_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

fn build_from_mailbox(config: &EmailRelayConfig) -> Result<Mailbox, String> {
    let addr: Address = config
        .from_address
        .trim()
        .parse()
        .map_err(|e| format!("发件人邮箱格式无效: {e}"))?;
    let display = config.from_name.trim();
    Ok(Mailbox::new(
        (!display.is_empty()).then(|| display.to_string()),
        addr,
    ))
}

fn is_inlineable_image_extension(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "tiff" | "tif" | "jfif"
    )
}

fn attachment_mime_for_extension(ext: &str) -> &'static str {
    match ext.to_ascii_lowercase().as_str() {
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "avif" => "image/avif",
        "pdf" => "application/pdf",
        "txt" | "log" | "md" => "text/plain",
        "json" => "application/json",
        "csv" => "text/csv",
        "zip" => "application/zip",
        _ => "application/octet-stream",
    }
}

fn convert_to_web_friendly_image(bytes: Vec<u8>, ext: &str) -> (Vec<u8>, String, String) {
    let lower_ext = ext.to_ascii_lowercase();
    match lower_ext.as_str() {
        "jpg" | "jpeg" | "jfif" => (bytes, "jpg".to_string(), "image/jpeg".to_string()),
        "gif" => (bytes, "gif".to_string(), "image/gif".to_string()),
        "png" => (bytes, "png".to_string(), "image/png".to_string()),
        _ => {
            if let Ok(dyn_img) = crate::core::thumbnail::decode_image_bounded_default(&bytes) {
                let mut png_bytes = Vec::new();
                let mut cursor = std::io::Cursor::new(&mut png_bytes);
                if dyn_img.write_to(&mut cursor, image::ImageFormat::Png).is_ok() {
                    return (png_bytes, "png".to_string(), "image/png".to_string());
                }
            }
            let mime = match lower_ext.as_str() {
                "webp" => "image/webp",
                "bmp" => "image/bmp",
                "tiff" | "tif" => "image/tiff",
                "svg" => "image/svg+xml",
                "ico" => "image/x-icon",
                "avif" => "image/avif",
                _ => "application/octet-stream",
            };
            (bytes, lower_ext, mime.to_string())
        }
    }
}

struct EmailInlineImage {
    cid: String,
    filename: String,
    mime_type: String,
    bytes: Vec<u8>,
}

struct EmailAttachment {
    filename: String,
    mime_type: String,
    bytes: Vec<u8>,
}

pub struct EmailService;

impl EmailService {
    fn build_transport(config: &EmailRelayConfig) -> Result<AsyncSmtpTransport<Tokio1Executor>, String> {
        let enc_mode = config.encryption.trim().to_ascii_lowercase();
        let effective_port = if config.smtp_port > 0 {
            config.smtp_port
        } else {
            match enc_mode.as_str() {
                "tls" => 465,
                "starttls" => 587,
                "none" | "" => 25,
                other => return Err(format!("不支持的 SMTP 加密模式: {other}")),
            }
        };

        let smtp_host = config.smtp_host.trim().to_string();
        let builder = match enc_mode.as_str() {
            "tls" => {
                let tls_params = TlsParameters::builder(smtp_host.clone())
                    .dangerous_accept_invalid_certs(config.allow_insecure_certs)
                    .dangerous_accept_invalid_hostnames(config.allow_insecure_certs)
                    .build()
                    .map_err(|e| format!("TLS build error: {e}"))?;
                AsyncSmtpTransport::<Tokio1Executor>::relay(&smtp_host)
                    .map_err(|e| format!("SMTP relay init error: {e}"))?
                    .port(effective_port)
                    .tls(Tls::Wrapper(tls_params))
            }
            "starttls" => {
                let tls_params = TlsParameters::builder(smtp_host.clone())
                    .dangerous_accept_invalid_certs(config.allow_insecure_certs)
                    .dangerous_accept_invalid_hostnames(config.allow_insecure_certs)
                    .build()
                    .map_err(|e| format!("TLS build error: {e}"))?;
                AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp_host)
                    .map_err(|e| format!("SMTP starttls init error: {e}"))?
                    .port(effective_port)
                    .tls(Tls::Required(tls_params))
            }
            "none" | "" => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&smtp_host)
                .port(effective_port),
            other => {
                return Err(format!(
                    "不支持的 SMTP 加密模式 '{other}'（仅允许 tls / starttls / none）"
                ));
            }
        };
        let builder = builder.timeout(Some(std::time::Duration::from_secs(30)));

        let clean_password = config.password.trim().to_string();
        let clean_username = if !config.username.trim().is_empty() {
            config.username.trim().to_string()
        } else {
            config.from_address.trim().to_string()
        };

        let transport = if !clean_username.is_empty() && !clean_password.is_empty() {
            builder
                .credentials(Credentials::new(clean_username, clean_password))
                .build()
        } else {
            builder.build()
        };
        Ok(transport)
    }

    pub async fn test_connection(
        config: &EmailRelayConfig,
        target_recipient: Option<String>,
    ) -> Result<String, String> {
        config.validate_connection_fields()?;
        let transport = Self::build_transport(config)?;

        let recipient_str = target_recipient
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| config.from_address.trim().to_string());

        let from_header = build_from_mailbox(config)?;
        let to_header = recipient_str
            .parse()
            .map_err(|e| format!("收件人邮箱格式无效: {e}"))?;

        let subject = format!("{}连通性测试 (Test Connection)", config.subject_prefix);
        let body = format!(
            "恭喜！Qollect 内部邮件中继测试成功。\r\n\r\nSMTP 服务器: {}:{}\r\n发件人: {}\r\n发送时间: {}",
            config.smtp_host,
            config.smtp_port,
            config.from_address,
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S")
        );

        let email = Message::builder()
            .from(from_header)
            .to(to_header)
            .subject(subject)
            .singlepart(SinglePart::plain(body))
            .map_err(|e| format!("构建测试邮件失败: {e}"))?;

        transport
            .send(email)
            .await
            .map_err(|e| format!("SMTP 发送失败: {e}"))?;

        Ok(format!("测试邮件已成功投递至 {recipient_str}"))
    }

    pub async fn send_item(
        config: &EmailRelayConfig,
        item: &ClipboardItem,
        image_dir: &Path,
        target_recipients: Vec<String>,
        custom_subject: Option<String>,
        body_note: Option<String>,
    ) -> Result<String, String> {
        config.validate()?;
        let transport = Self::build_transport(config)?;

        let cleaned_targets: Vec<String> = target_recipients
            .into_iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
        let cleaned_defaults: Vec<String> = config
            .default_recipients
            .iter()
            .map(|r| r.trim().to_string())
            .filter(|r| !r.is_empty())
            .collect();
        let final_recipients = if !cleaned_targets.is_empty() {
            cleaned_targets
        } else if config.send_to_self_by_default {
            vec![config.from_address.trim().to_string()]
        } else if !cleaned_defaults.is_empty() {
            cleaned_defaults
        } else {
            vec![config.from_address.trim().to_string()]
        };
        if final_recipients.is_empty() || final_recipients.iter().all(|r| r.is_empty()) {
            return Err("未指定收件人邮箱".into());
        }

        let from_header = build_from_mailbox(config)?;
        let timestamp_str = chrono::Local::now().format("%Y%m%d_%H%M%S").to_string();
        let text_content = item.content.as_deref().unwrap_or("");
        let (inline_images, file_attachments) =
            collect_item_assets(item, image_dir, text_content, &timestamp_str).await?;

        if item.type_ == "image" && inline_images.is_empty() {
            return Err("图片文件不存在、超出 20MB 限制或无法读取，已取消发送以避免寄出空占位邮件".into());
        }
        if item.type_ == "file" && inline_images.is_empty() && file_attachments.is_empty() {
            return Err("没有可附加的有效文件（不支持文件夹、缺失路径、远程 UNC 路径或超出 20MB 限制）".into());
        }

        let is_image_asset =
            item.type_ == "image" || (!inline_images.is_empty() && file_attachments.is_empty());
        let default_subject = build_default_subject(
            &config.subject_prefix,
            is_image_asset,
            &item.type_,
            text_content,
            &timestamp_str,
        );
        let subject = custom_subject
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(default_subject);

        let mut email_builder = Message::builder().from(from_header).subject(subject);
        for recipient in &final_recipients {
            let to_header = recipient
                .trim()
                .parse()
                .map_err(|e| format!("收件人邮箱格式无效 ({recipient}): {e}"))?;
            email_builder = email_builder.to(to_header);
        }

        let share_time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
        let type_desc = if is_image_asset {
            "图片资产 (已内嵌展示)"
        } else if item.type_ == "file" {
            "本地文件资产"
        } else {
            "文本 / 代码资产"
        };
        let source_app = item.metadata.as_ref().and_then(|meta_str| {
            serde_json::from_str::<serde_json::Value>(meta_str)
                .ok()?
                .get("source_app")?
                .as_str()
                .map(str::to_string)
        });
        let template_input = EmailTemplateInput {
            item,
            type_desc,
            share_time: &share_time,
            source_app: source_app.as_deref(),
            body_note: body_note.as_deref(),
            text_content,
            inline_images: inline_images
                .iter()
                .map(|i| EmailInlineImageRef {
                    cid: &i.cid,
                    filename: &i.filename,
                })
                .collect(),
            attachment_filenames: file_attachments.iter().map(|a| a.filename.as_str()).collect(),
        };
        let plain_body = build_plain_body(&template_input);
        let html_body = build_html_body(&template_input);
        let email = assemble_mime(email_builder, plain_body, html_body, inline_images, file_attachments)?;

        transport
            .send(email)
            .await
            .map_err(|e| format!("邮件发送失败: {e}"))?;
        Ok(final_recipients.join(", "))
    }
}

async fn collect_item_assets(
    item: &ClipboardItem,
    image_dir: &Path,
    text_content: &str,
    timestamp_str: &str,
) -> Result<(Vec<EmailInlineImage>, Vec<EmailAttachment>), String> {
    let mut inline_images = Vec::new();
    let mut file_attachments = Vec::new();
    let mut total_bytes = 0usize;

    if item.type_ == "image" {
        if let Some(ref paths_str) = item.image_paths {
            let candidates: Vec<String> =
                if let Ok(paths) = serde_json::from_str::<serde_json::Value>(paths_str) {
                    ["original", "raw", "thumbnail"]
                        .into_iter()
                        .filter_map(|k| paths.get(k).and_then(|v| v.as_str()).map(str::to_string))
                        .collect()
                } else {
                    let trimmed = paths_str.trim();
                    if trimmed.is_empty() {
                        Vec::new()
                    } else {
                        vec![trimmed.to_string()]
                    }
                };
            let chosen = candidates.iter().find_map(|p| {
                let canonical = crate::core::safe_open::canonicalize_non_unc_path(p).ok()?;
                crate::core::safe_open::is_path_within_dir(&canonical, image_dir)
                    .then_some(canonical)
            });
            if let Some(img_path) = chosen {
                if let Ok(meta) = tokio::fs::metadata(&img_path).await {
                    if meta.is_file() && meta.len() <= MAX_EMAIL_SINGLE_FILE_BYTES {
                        if let Ok(raw_bytes) = tokio::fs::read(&img_path).await {
                            let ext = img_path
                                .extension()
                                .and_then(|e| e.to_str())
                                .unwrap_or("png")
                                .to_string();
                            let (bytes, safe_ext, mime) = tokio::task::spawn_blocking(move || {
                                convert_to_web_friendly_image(raw_bytes, &ext)
                            })
                            .await
                            .map_err(|e| format!("图片转码失败: {e}"))?;
                            if bytes.len() <= MAX_EMAIL_TOTAL_ATTACHMENT_BYTES {
                                inline_images.push(EmailInlineImage {
                                    cid: "qollect_img_0".to_string(),
                                    filename: format!("qollect_img_{timestamp_str}.{safe_ext}"),
                                    mime_type: mime,
                                    bytes,
                                });
                            }
                        }
                    }
                }
            }
        }
    } else if item.type_ == "file" {
        for path_str in text_content
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .take(MAX_EMAIL_ATTACHMENTS)
        {
            let Ok(canonical) = crate::core::safe_open::canonicalize_non_unc_path(path_str) else {
                continue;
            };
            if crate::core::safe_open::is_sensitive_app_data_path(&canonical) {
                continue;
            }
            let Ok(metadata) = tokio::fs::metadata(&canonical).await else {
                continue;
            };
            if !metadata.is_file() || metadata.len() > MAX_EMAIL_SINGLE_FILE_BYTES {
                continue;
            }
            if total_bytes.saturating_add(metadata.len() as usize) > MAX_EMAIL_TOTAL_ATTACHMENT_BYTES
            {
                continue;
            }
            let Ok(raw_bytes) = tokio::fs::read(&canonical).await else {
                continue;
            };
            let ext = canonical
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_string();
            let original_name = canonical
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment")
                .to_string();
            if is_inlineable_image_extension(&ext) {
                let ext_conv = ext.clone();
                let (bytes, safe_ext, mime) = tokio::task::spawn_blocking(move || {
                    convert_to_web_friendly_image(raw_bytes, &ext_conv)
                })
                .await
                .map_err(|e| format!("图片转码失败: {e}"))?;
                if total_bytes.saturating_add(bytes.len()) > MAX_EMAIL_TOTAL_ATTACHMENT_BYTES {
                    continue;
                }
                total_bytes = total_bytes.saturating_add(bytes.len());
                let final_name = if safe_ext != ext.to_lowercase() {
                    let stem = Path::new(&original_name)
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("image");
                    format!("{stem}.{safe_ext}")
                } else {
                    original_name
                };
                inline_images.push(EmailInlineImage {
                    cid: format!("qollect_img_{}", inline_images.len()),
                    filename: final_name,
                    mime_type: mime,
                    bytes,
                });
            } else {
                total_bytes = total_bytes.saturating_add(raw_bytes.len());
                file_attachments.push(EmailAttachment {
                    filename: original_name,
                    mime_type: attachment_mime_for_extension(&ext).to_string(),
                    bytes: raw_bytes,
                });
            }
        }
    }
    Ok((inline_images, file_attachments))
}

fn assemble_mime(
    email_builder: lettre::message::MessageBuilder,
    plain_body: String,
    html_body: String,
    inline_images: Vec<EmailInlineImage>,
    file_attachments: Vec<EmailAttachment>,
) -> Result<Message, String> {
    let parse_ct = |m: &str, fallback: &str| -> Result<ContentType, String> {
        ContentType::parse(m)
            .or_else(|_| ContentType::parse(fallback))
            .map_err(|e| format!("解析附件 MIME 类型失败 ({fallback}): {e}"))
    };
    if !inline_images.is_empty() {
        let mut related = MultiPart::related().singlepart(SinglePart::html(html_body));
        for img in inline_images {
            let ct = parse_ct(&img.mime_type, "image/png")?;
            related = related.singlepart(
                Attachment::new_inline_with_name(img.cid, img.filename).body(img.bytes, ct),
            );
        }
        let alternative = MultiPart::alternative()
            .singlepart(SinglePart::plain(plain_body))
            .multipart(related);
        if !file_attachments.is_empty() {
            let mut mixed = MultiPart::mixed().multipart(alternative);
            for att in file_attachments {
                let ct = parse_ct(&att.mime_type, "application/octet-stream")?;
                mixed = mixed.singlepart(Attachment::new(att.filename).body(att.bytes, ct));
            }
            email_builder
                .multipart(mixed)
                .map_err(|e| format!("构建多部分邮件失败: {e}"))
        } else {
            email_builder
                .multipart(alternative)
                .map_err(|e| format!("构建邮件失败: {e}"))
        }
    } else if !file_attachments.is_empty() {
        let alternative = MultiPart::alternative()
            .singlepart(SinglePart::plain(plain_body))
            .singlepart(SinglePart::html(html_body));
        let mut mixed = MultiPart::mixed().multipart(alternative);
        for att in file_attachments {
            let ct = parse_ct(&att.mime_type, "application/octet-stream")?;
            mixed = mixed.singlepart(Attachment::new(att.filename).body(att.bytes, ct));
        }
        email_builder
            .multipart(mixed)
            .map_err(|e| format!("构建多部分邮件失败: {e}"))
    } else {
        let alternative = MultiPart::alternative()
            .singlepart(SinglePart::plain(plain_body))
            .singlepart(SinglePart::html(html_body));
        email_builder
            .multipart(alternative)
            .map_err(|e| format!("构建邮件失败: {e}"))
    }
}
