//! [CORE MANDATORY FEATURE — DO NOT REMOVE]
//! Plain-text and responsive HTML email templates (with RFC 2387 CID inline images,
//! one-click text/OCR/image copy buttons, and script-disabled select-all fallback).
//! Modularize or harden freely, NEVER delete or disable.

use crate::core::models::ClipboardItem;

pub(super) struct EmailInlineImageRef<'a> {
    pub cid: &'a str,
    pub filename: &'a str,
}

pub(super) struct EmailTemplateInput<'a> {
    pub item: &'a ClipboardItem,
    pub type_desc: &'a str,
    pub share_time: &'a str,
    pub source_app: Option<&'a str>,
    pub body_note: Option<&'a str>,
    pub text_content: &'a str,
    pub inline_images: Vec<EmailInlineImageRef<'a>>,
    pub attachment_filenames: Vec<&'a str>,
}

pub(super) fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

pub(super) fn build_default_subject(
    subject_prefix: &str,
    is_image_asset: bool,
    item_type: &str,
    text_content: &str,
    timestamp_str: &str,
) -> String {
    if is_image_asset {
        format!("{subject_prefix}收集箱分享 | 图片资产_{timestamp_str}")
    } else if item_type == "file" {
        format!("{subject_prefix}收集箱分享 | 文件资产_{timestamp_str}")
    } else {
        let snippet = text_content
            .chars()
            .take(25)
            .collect::<String>()
            .replace(['\r', '\n'], " ");
        let trimmed = snippet.trim();
        if trimmed.is_empty() {
            format!("{subject_prefix}收集箱文字分享_{timestamp_str}")
        } else {
            format!("{subject_prefix}收集箱文字分享 | {trimmed}")
        }
    }
}

pub(super) fn build_plain_body(input: &EmailTemplateInput<'_>) -> String {
    let mut plain_body = String::new();
    if let Some(note) = input.body_note.map(str::trim).filter(|s| !s.is_empty()) {
        plain_body.push_str("【分享附言】\r\n");
        plain_body.push_str(note);
        plain_body.push_str("\r\n\r\n----------------------------------------\r\n");
    }
    plain_body.push_str("【Qollect 收集箱内容分享】\r\n");
    plain_body.push_str(&format!("资产类型: {}\r\n", input.type_desc));
    plain_body.push_str(&format!("分享时间: {}\r\n", input.share_time));
    if let Some(app) = input.source_app.map(str::trim).filter(|s| !s.is_empty()) {
        plain_body.push_str(&format!("来源应用: {app}\r\n"));
    }
    if let Some(note) = input
        .item
        .user_note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        plain_body.push_str(&format!("条目备注: {note}\r\n"));
    }
    if let Some(tags) = input
        .item
        .tags
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "[]")
    {
        plain_body.push_str(&format!("关联标签: {tags}\r\n"));
    }
    plain_body.push_str("----------------------------------------\r\n");

    if !input.inline_images.is_empty() {
        for img in &input.inline_images {
            plain_body.push_str(&format!("[图片内容已内嵌展示: {}]\r\n", img.filename));
        }
        if let Some(ocr) = input
            .item
            .ocr_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            plain_body.push_str("\r\n【图片识别文本 (OCR)】\r\n");
            plain_body.push_str(ocr);
            plain_body.push_str("\r\n");
        }
    }
    if !input.attachment_filenames.is_empty() {
        plain_body.push_str("\r\n【包含附件列表】\r\n");
        for name in &input.attachment_filenames {
            plain_body.push_str(&format!("- {name}\r\n"));
        }
    }
    if input.inline_images.is_empty()
        && input.attachment_filenames.is_empty()
        && !input.text_content.is_empty()
    {
        plain_body.push_str("\r\n【正文内容】\r\n");
        plain_body.push_str(input.text_content);
        plain_body.push_str("\r\n");
    }
    plain_body
}

pub(super) fn build_html_body(input: &EmailTemplateInput<'_>) -> String {
    let mut html_body = String::from(
        r##"<!DOCTYPE html>
<html>
<head>
<meta charset="utf-8">
<style>
body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif; background-color: #f8fafc; color: #1e293b; margin: 0; padding: 20px; }
.card { max-width: 640px; margin: 0 auto; background: #ffffff; border-radius: 12px; border: 1px solid #e2e8f0; box-shadow: 0 4px 16px rgba(0,0,0,0.06); overflow: hidden; }
.header { background: linear-gradient(135deg, #3b82f6 0%, #2563eb 100%); color: #ffffff; padding: 18px 24px; }
.header h2 { margin: 0; font-size: 18px; font-weight: 600; }
.header p { margin: 4px 0 0 0; font-size: 12px; opacity: 0.9; }
.note-box { margin: 16px 24px 0 24px; background: #eff6ff; border: 1px solid #bfdbfe; border-left: 4px solid #3b82f6; border-radius: 6px; padding: 12px 16px; font-size: 13px; color: #1e40af; line-height: 1.5; }
.meta { padding: 14px 24px; background: #f8fafc; border-bottom: 1px solid #e2e8f0; font-size: 13px; line-height: 1.6; color: #475569; margin-top: 14px; }
.meta-row { display: flex; margin-bottom: 4px; }
.meta-label { font-weight: 600; width: 75px; color: #334155; flex-shrink: 0; }
.content { padding: 20px 24px; }
.content-block { margin-bottom: 16px; }
.content-toolbar { display: flex; align-items: center; justify-content: space-between; margin-bottom: 8px; flex-wrap: wrap; gap: 6px; }
.toolbar-actions { display: inline-flex; align-items: center; gap: 8px; }
.content-title { font-size: 13px; font-weight: 600; color: #334155; }
.qollect-tip-badge { font-size: 11px; color: #475569; background: #eff6ff; border: 1px solid #bfdbfe; padding: 3px 8px; border-radius: 6px; display: inline-flex; align-items: center; font-weight: 500; }
.qollect-copy-btn { display: inline-flex; align-items: center; gap: 5px; padding: 5px 12px; font-size: 12px; font-weight: 500; color: #2563eb; background: #eff6ff; border: 1px solid #bfdbfe; border-radius: 6px; cursor: pointer; text-decoration: none; font-family: inherit; transition: all 0.15s ease; }
.qollect-copy-btn:hover { background: #dbeafe; border-color: #93c5fd; color: #1d4ed8; }
.img-container { text-align: center; margin: 8px 0; }
.img-container img { max-width: 100%; height: auto; border-radius: 8px; border: 1px solid #e2e8f0; box-shadow: 0 4px 12px rgba(0,0,0,0.08); display: block; margin: 0 auto; }
.ocr-box { background: #f8fafc; border: 1px solid #e2e8f0; border-left: 4px solid #3b82f6; border-radius: 6px; padding: 14px 18px; }
.ocr-content, .text-content { margin: 0; font-family: ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace; font-size: 13px; line-height: 1.6; white-space: pre-wrap; word-break: break-word; color: #1e293b; user-select: all; -webkit-user-select: all; -moz-user-select: all; -ms-user-select: all; cursor: pointer; box-sizing: border-box; }
.text-content { background: #f8fafc; padding: 16px; border-radius: 6px; border: 1px solid #e2e8f0; transition: border-color 0.15s, background-color 0.15s; }
.text-content:hover, .ocr-content:hover { border-color: #93c5fd; background-color: #f1f5f9; }
.footer { padding: 14px 24px; background: #f8fafc; border-top: 1px solid #e2e8f0; text-align: center; font-size: 12px; color: #94a3b8; }
</style>
</head>
<body>
<div class="card">
<div class="header">
  <h2>Qollect 收集箱分享</h2>
  <p>来自桌面端 Qollect 剪贴板管理器的安全分享</p>
</div>
"##,
    );

    if let Some(note) = input.body_note.map(str::trim).filter(|s| !s.is_empty()) {
        html_body.push_str(&format!(
            "<div class=\"note-box\"><strong>附言：</strong>{}</div>\n",
            html_escape(note)
        ));
    }

    html_body.push_str("<div class=\"meta\">\r\n");
    html_body.push_str(&format!(
        "  <div class=\"meta-row\"><span class=\"meta-label\">资产类型:</span><span>{}</span></div>\n  <div class=\"meta-row\"><span class=\"meta-label\">分享时间:</span><span>{}</span></div>",
        html_escape(input.type_desc),
        html_escape(input.share_time)
    ));
    if let Some(app) = input.source_app.map(str::trim).filter(|s| !s.is_empty()) {
        html_body.push_str(&format!(
            "\n  <div class=\"meta-row\"><span class=\"meta-label\">来源应用:</span><span>{}</span></div>",
            html_escape(app)
        ));
    }
    if let Some(note) = input
        .item
        .user_note
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        html_body.push_str(&format!(
            "\n  <div class=\"meta-row\"><span class=\"meta-label\">条目备注:</span><span>{}</span></div>",
            html_escape(note)
        ));
    }
    if let Some(tags) = input
        .item
        .tags
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "[]")
    {
        html_body.push_str(&format!(
            "\n  <div class=\"meta-row\"><span class=\"meta-label\">关联标签:</span><span>{}</span></div>",
            html_escape(tags)
        ));
    }
    html_body.push_str("\r\n</div>\r\n<div class=\"content\">\r\n");

    if !input.inline_images.is_empty() {
        for (idx, img) in input.inline_images.iter().enumerate() {
            let img_id = format!("qollect-img-asset-{idx}");
            let title = if input.inline_images.len() > 1 {
                format!("图片资产 #{} ({})", idx + 1, html_escape(img.filename))
            } else {
                "图片资产".to_string()
            };
            html_body.push_str(&format!(
                r##"  <div class="content-block">
    <div class="content-toolbar">
      <span class="content-title">{title}</span>
      <div class="toolbar-actions">
        <span class="qollect-tip-badge">💡 右键“复制图片”或长按复制</span>
        <button type="button" class="qollect-copy-btn" onclick="qollectCopyImageById('{img_id}', this)" title="一键复制图片">🖼️ 一键复制图片</button>
      </div>
    </div>
    <div class="img-container">
      <img id="{img_id}" src="cid:{}" alt="{}" />
    </div>
  </div>
"##,
                img.cid,
                html_escape(img.filename)
            ));
        }
        if input.item.type_ == "file" {
            let safe_names = input
                .inline_images
                .iter()
                .map(|img| img.filename)
                .collect::<Vec<_>>()
                .join(", ");
            if !safe_names.is_empty() {
                html_body.push_str(&format!(
                    "  <div style=\"font-size: 12px; color: #64748b; margin: -6px 0 16px 0; padding: 0 4px; word-break: break-all;\"><strong>已附图片文件：</strong>{}</div>\n",
                    html_escape(&safe_names)
                ));
            }
        }
        if let Some(ocr) = input
            .item
            .ocr_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            html_body.push_str(&format!(
                r##"  <div class="content-block" style="margin-top: 18px;">
    <div class="content-toolbar">
      <span class="content-title">图片识别文本 (OCR)</span>
      <div class="toolbar-actions">
        <span class="qollect-tip-badge">💡 单击框内全选 · 按 Ctrl+C 复制</span>
        <button type="button" class="qollect-copy-btn" onclick="qollectCopyText(this)" title="复制识别出的文本">📋 复制识别文本</button>
      </div>
    </div>
    <div class="ocr-box">
      <pre class="ocr-content copy-target">{}</pre>
    </div>
  </div>
"##,
                html_escape(ocr)
            ));
        }
    }

    if !input.attachment_filenames.is_empty() {
        html_body.push_str(
            r##"  <div class="content-block">
    <div class="content-toolbar">
      <span class="content-title">包含附件列表</span>
      <div class="toolbar-actions">
        <span class="qollect-tip-badge">💡 单击框内全选 · 按 Ctrl+C 复制</span>
        <button type="button" class="qollect-copy-btn" onclick="qollectCopyText(this)" title="复制附件列表">📋 复制列表</button>
      </div>
    </div>
    <div class="ocr-box">
      <pre class="ocr-content copy-target">"##,
        );
        for name in &input.attachment_filenames {
            html_body.push_str(&format!("📎 {}\r\n", html_escape(name)));
        }
        html_body.push_str("</pre>\n    </div>\n  </div>\n");
    }

    if input.inline_images.is_empty()
        && input.attachment_filenames.is_empty()
        && !input.text_content.is_empty()
    {
        html_body.push_str(&format!(
            r##"  <div class="content-block">
    <div class="content-toolbar">
      <span class="content-title">正文内容</span>
      <div class="toolbar-actions">
        <span class="qollect-tip-badge">💡 单击框内全选 · 按 Ctrl+C 复制</span>
        <button type="button" class="qollect-copy-btn" onclick="qollectCopyText(this)" title="一键复制正文内容">📋 一键复制内容</button>
      </div>
    </div>
    <pre class="text-content copy-target">{}</pre>
  </div>
"##,
            html_escape(input.text_content)
        ));
    }

    html_body.push_str(HTML_FOOTER_AND_COPY_SCRIPT);
    html_body
}

const HTML_FOOTER_AND_COPY_SCRIPT: &str = r##"</div>
<div class="footer">
  <p style="margin: 0 0 4px 0; font-weight: 500; color: #64748b;">由 Qollect 剪贴板提供支持</p>
  <p style="margin: 0; font-size: 11px; color: #94a3b8;">💡 提示：若您的邮件客户端安全策略禁用了按钮脚本，直接单击上方正文框即可一键全选全部文本，按 Ctrl+C (Mac ⌘+C) 或长按即可秒速复制。</p>
</div>
</div>
<script>
function qollectSelectTarget(el) {
  if (!el) return;
  try { var r = document.createRange(); r.selectNodeContents(el); var s = window.getSelection(); s.removeAllRanges(); s.addRange(r); } catch(e) {}
}
function qollectCopyText(btn) {
  try {
    var block = btn.closest ? btn.closest('.content-block') : btn.parentNode.parentNode.parentNode;
    var target = block ? block.querySelector('.copy-target') : null;
    if (!target) return;
    qollectSelectTarget(target);
    var text = target.innerText || target.textContent || '';
    if (!text) return;
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(function() { qollectShowFeedback(btn, '已复制 ✓', true); }).catch(function() { qollectExecCommandCopy(text, btn, target); });
    } else { qollectExecCommandCopy(text, btn, target); }
  } catch(e) { qollectShowFeedback(btn, '已全选，按 Ctrl+C 复制', true); }
}
function qollectExecCommandCopy(text, btn, target) {
  try {
    var ok = false;
    try { ok = document.execCommand('copy'); } catch(_) {}
    if (!ok) {
      var ta = document.createElement('textarea'); ta.value = text; ta.style.position = 'fixed'; ta.style.left = '-9999px'; ta.style.opacity = '0';
      document.body.appendChild(ta); ta.focus(); ta.select(); ok = document.execCommand('copy'); document.body.removeChild(ta);
    }
    if (ok) { qollectShowFeedback(btn, '已复制 ✓', true); } else { if (target) qollectSelectTarget(target); qollectShowFeedback(btn, '已全选，按 Ctrl+C 复制', true); }
  } catch(e) { if (target) qollectSelectTarget(target); qollectShowFeedback(btn, '已全选，按 Ctrl+C 复制', true); }
}
function qollectCopyImageById(id, btn) {
  try {
    var img = document.getElementById(id); if (!img) return;
    if (!navigator.clipboard || !window.ClipboardItem) { qollectSelectImg(img, btn); return; }
    var c = document.createElement('canvas'); c.width = img.naturalWidth || img.width || 600; c.height = img.naturalHeight || img.height || 400;
    c.getContext('2d').drawImage(img, 0, 0);
    c.toBlob(function(blob) {
      if (!blob) { qollectSelectImg(img, btn); return; }
      navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]).then(function() { qollectShowFeedback(btn, '图片已复制 ✓', true); }).catch(function() { qollectSelectImg(img, btn); });
    }, 'image/png');
  } catch(e) { var n = document.getElementById(id); if (n) qollectSelectImg(n, btn); }
}
function qollectSelectImg(img, btn) {
  try { var r = document.createRange(); r.selectNode(img); var s = window.getSelection(); s.removeAllRanges(); s.addRange(r); qollectShowFeedback(btn, '已选中图片，按 Ctrl+C 复制', true); }
  catch(e) { qollectShowFeedback(btn, '请右键图片复制', false); }
}
function qollectShowFeedback(btn, msg, ok) {
  if (!btn) return;
  var old = btn.getAttribute('data-original-html'); if (!old) { old = btn.innerHTML; btn.setAttribute('data-original-html', old); }
  btn.textContent = msg; btn.style.background = ok ? '#ecfdf5' : '#fef2f2'; btn.style.borderColor = ok ? '#a7f3d0' : '#fecaca'; btn.style.color = ok ? '#059669' : '#dc2626';
  setTimeout(function() { btn.innerHTML = old; btn.style.background = '#eff6ff'; btn.style.borderColor = '#bfdbfe'; btn.style.color = '#2563eb'; }, 2200);
}
</script>
</body>
</html>"##;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::WindowMetadata;

    #[test]
    fn escapes_html_and_renders_cid_ocr_and_attachments_safely() {
        assert_eq!(html_escape("<script>'\"&"), "&lt;script&gt;&#39;&quot;&amp;");

        let mut item = ClipboardItem::new_text(
            "<img onerror=alert(1)>".to_string(),
            WindowMetadata {
                source_app: "Edge".to_string(),
                window_title: "Intranet".to_string(),
                source_url: None,
                is_self: false,
            },
        );
        item.type_ = "image".to_string();
        item.ocr_text = Some("验证码 <b>123456</b>".to_string());

        let input = EmailTemplateInput {
            item: &item,
            type_desc: "图片资产 (已内嵌展示)",
            share_time: "2026-12-29 12:00:00",
            source_app: Some("Edge"),
            body_note: Some("发给自己 <内网>"),
            text_content: "",
            inline_images: vec![EmailInlineImageRef {
                cid: "qollect_img_0",
                filename: "shot.png",
            }],
            attachment_filenames: vec!["report.pdf"],
        };
        let plain = build_plain_body(&input);
        assert!(plain.contains("qollect_img_0") == false);
        assert!(plain.contains("shot.png"));
        assert!(plain.contains("验证码 <b>123456</b>"));
        assert!(plain.contains("report.pdf"));

        let html = build_html_body(&input);
        assert!(html.contains("src=\"cid:qollect_img_0\""));
        assert!(html.contains("&lt;b&gt;123456&lt;/b&gt;"));
        assert!(html.contains("发给自己 &lt;内网&gt;"));
        assert!(html.contains("qollectCopyImageById"));
        assert!(html.contains("qollectCopyText"));
    }
}
