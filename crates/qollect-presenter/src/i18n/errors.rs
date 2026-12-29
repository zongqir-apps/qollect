use super::Locale;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorMessageKey {
    ItemNotFound,
    ItemMissingOrDeleted,
    ReadOriginalFailed,
    ImagePathMissing,
    FilePathEmpty,
    RevealUnsupportedType,
    ImageOutsideManagedDir,
    RevealTaskFailed,
    EmptyBackup,
    InvalidInput,
    Storage,
    Network,
    Clipboard,
    PermissionDenied,
    Cancelled,
    Internal,
    CleanupMaxItemsInvalid,
    CleanupMaxItemsOutOfRange,
    CleanupMaxAgeInvalid,
    CleanupMaxAgeOutOfRange,
    CollectorHttpsRequired,
    EmailRelayDisabled,
    EmailConfigLoadFailed,
    EmailConfigSaveFailed,
    EmailTestFailed,
    CopyFailed,
    StartupInitFailed,
    SerializationFailed,
    ShareRelayNotConfigured,
}

impl ErrorMessageKey {
    #[cfg(test)]
    pub const ALL: [Self; 29] = [
        Self::ItemNotFound,
        Self::ItemMissingOrDeleted,
        Self::ReadOriginalFailed,
        Self::ImagePathMissing,
        Self::FilePathEmpty,
        Self::RevealUnsupportedType,
        Self::ImageOutsideManagedDir,
        Self::RevealTaskFailed,
        Self::EmptyBackup,
        Self::InvalidInput,
        Self::Storage,
        Self::Network,
        Self::Clipboard,
        Self::PermissionDenied,
        Self::Cancelled,
        Self::Internal,
        Self::CleanupMaxItemsInvalid,
        Self::CleanupMaxItemsOutOfRange,
        Self::CleanupMaxAgeInvalid,
        Self::CleanupMaxAgeOutOfRange,
        Self::CollectorHttpsRequired,
        Self::EmailRelayDisabled,
        Self::EmailConfigLoadFailed,
        Self::EmailConfigSaveFailed,
        Self::EmailTestFailed,
        Self::CopyFailed,
        Self::StartupInitFailed,
        Self::SerializationFailed,
        Self::ShareRelayNotConfigured,
    ];
}

pub fn format_error(locale: Locale, key: ErrorMessageKey, detail: Option<&str>) -> String {
    let base = match (key, locale) {
        (ErrorMessageKey::ItemNotFound, Locale::ZhCn) => "找不到该条目，可能已被删除",
        (ErrorMessageKey::ItemNotFound, Locale::EnUs) => "Item not found or already deleted",
        (ErrorMessageKey::ItemMissingOrDeleted, Locale::ZhCn) => "条目不存在或已被删除",
        (ErrorMessageKey::ItemMissingOrDeleted, Locale::EnUs) => "Item does not exist or was deleted",
        (ErrorMessageKey::ReadOriginalFailed, Locale::ZhCn) => "读取原文失败",
        (ErrorMessageKey::ReadOriginalFailed, Locale::EnUs) => "Failed to read original content",
        (ErrorMessageKey::ImagePathMissing, Locale::ZhCn) => "找不到图片文件路径",
        (ErrorMessageKey::ImagePathMissing, Locale::EnUs) => "Image file path not found",
        (ErrorMessageKey::FilePathEmpty, Locale::ZhCn) => "文件路径为空",
        (ErrorMessageKey::FilePathEmpty, Locale::EnUs) => "File path is empty",
        (ErrorMessageKey::RevealUnsupportedType, Locale::ZhCn) => "仅支持在文件夹中显示图片或文件",
        (ErrorMessageKey::RevealUnsupportedType, Locale::EnUs) => {
            "Only images and files can be revealed in folder"
        }
        (ErrorMessageKey::ImageOutsideManagedDir, Locale::ZhCn) => "图片路径超出受管目录范围",
        (ErrorMessageKey::ImageOutsideManagedDir, Locale::EnUs) => {
            "Image path is outside the managed directory"
        }
        (ErrorMessageKey::RevealTaskFailed, Locale::ZhCn) => "打开目录任务失败",
        (ErrorMessageKey::RevealTaskFailed, Locale::EnUs) => "Failed to reveal item in folder",
        (ErrorMessageKey::EmptyBackup, Locale::ZhCn) => "备份内容为空",
        (ErrorMessageKey::EmptyBackup, Locale::EnUs) => "Backup content is empty",
        (ErrorMessageKey::InvalidInput, Locale::ZhCn) => "输入参数无效",
        (ErrorMessageKey::InvalidInput, Locale::EnUs) => "Invalid input",
        (ErrorMessageKey::Storage, Locale::ZhCn) => "存储操作失败",
        (ErrorMessageKey::Storage, Locale::EnUs) => "Storage operation failed",
        (ErrorMessageKey::Network, Locale::ZhCn) => "网络请求失败",
        (ErrorMessageKey::Network, Locale::EnUs) => "Network request failed",
        (ErrorMessageKey::Clipboard, Locale::ZhCn) => "剪贴板操作失败",
        (ErrorMessageKey::Clipboard, Locale::EnUs) => "Clipboard operation failed",
        (ErrorMessageKey::PermissionDenied, Locale::ZhCn) => "权限不足",
        (ErrorMessageKey::PermissionDenied, Locale::EnUs) => "Permission denied",
        (ErrorMessageKey::Cancelled, Locale::ZhCn) => "操作已取消",
        (ErrorMessageKey::Cancelled, Locale::EnUs) => "Operation cancelled",
        (ErrorMessageKey::Internal, Locale::ZhCn) => "内部错误",
        (ErrorMessageKey::Internal, Locale::EnUs) => "Internal error",
        (ErrorMessageKey::CleanupMaxItemsInvalid, Locale::ZhCn) => {
            "最大保留条数必须为整数（范围 100 ~ 999999）"
        }
        (ErrorMessageKey::CleanupMaxItemsInvalid, Locale::EnUs) => {
            "Max retained items must be an integer (100 - 999999)"
        }
        (ErrorMessageKey::CleanupMaxItemsOutOfRange, Locale::ZhCn) => {
            "最大保留条数须在 100 ~ 999999 之间（禁止填 0 防误删）"
        }
        (ErrorMessageKey::CleanupMaxItemsOutOfRange, Locale::EnUs) => {
            "Max retained items must be between 100 and 999999"
        }
        (ErrorMessageKey::CleanupMaxAgeInvalid, Locale::ZhCn) => {
            "最长保留天数必须为整数（范围 1 ~ 3650）"
        }
        (ErrorMessageKey::CleanupMaxAgeInvalid, Locale::EnUs) => {
            "Max retention days must be an integer (1 - 3650)"
        }
        (ErrorMessageKey::CleanupMaxAgeOutOfRange, Locale::ZhCn) => {
            "最长保留天数须在 1 ~ 3650 天之间（禁止填 0 防误删）"
        }
        (ErrorMessageKey::CleanupMaxAgeOutOfRange, Locale::EnUs) => {
            "Max retention days must be between 1 and 3650"
        }
        (ErrorMessageKey::CollectorHttpsRequired, Locale::ZhCn) => {
            "远程 Collector 端点必须使用 HTTPS（仅本机允许 HTTP）"
        }
        (ErrorMessageKey::CollectorHttpsRequired, Locale::EnUs) => {
            "Remote Collector endpoints must use HTTPS (HTTP allowed only for localhost)"
        }
        (ErrorMessageKey::EmailRelayDisabled, Locale::ZhCn) => {
            "邮件中继尚未启用，请先配置 SMTP 并开启"
        }
        (ErrorMessageKey::EmailRelayDisabled, Locale::EnUs) => {
            "Email relay is disabled. Configure and enable SMTP first."
        }
        (ErrorMessageKey::EmailConfigLoadFailed, Locale::ZhCn) => "读取邮箱配置失败",
        (ErrorMessageKey::EmailConfigLoadFailed, Locale::EnUs) => "Failed to load email config",
        (ErrorMessageKey::EmailConfigSaveFailed, Locale::ZhCn) => "保存邮箱配置失败",
        (ErrorMessageKey::EmailConfigSaveFailed, Locale::EnUs) => "Failed to save email config",
        (ErrorMessageKey::EmailTestFailed, Locale::ZhCn) => "SMTP 测试失败",
        (ErrorMessageKey::EmailTestFailed, Locale::EnUs) => "SMTP test failed",
        (ErrorMessageKey::CopyFailed, Locale::ZhCn) => "复制失败",
        (ErrorMessageKey::CopyFailed, Locale::EnUs) => "Copy failed",
        (ErrorMessageKey::StartupInitFailed, Locale::ZhCn) => "应用初始化失败",
        (ErrorMessageKey::StartupInitFailed, Locale::EnUs) => "Failed to initialize application",
        (ErrorMessageKey::SerializationFailed, Locale::ZhCn) => "数据序列化失败",
        (ErrorMessageKey::SerializationFailed, Locale::EnUs) => "Failed to serialize data",
        (ErrorMessageKey::ShareRelayNotConfigured, Locale::ZhCn) => {
            "超过 450 字节或媒体内容需通过自托管加密中继分享；请在「设置 → 集成与识别」配置中继地址与可选 Token"
        }
        (ErrorMessageKey::ShareRelayNotConfigured, Locale::EnUs) => {
            "Payloads over 450 bytes or media require a self-hosted E2EE share relay. Configure it in Settings → Integrations."
        }
    };

    match detail.map(str::trim).filter(|s| !s.is_empty()) {
        Some(d) => format!("{base}: {d}"),
        None => base.to_string(),
    }
}
