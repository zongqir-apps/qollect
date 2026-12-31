use std::borrow::Cow;
use std::sync::{Arc, OnceLock};
use gpui_kit::{AssetSource, Image, ImageFormat, Result, SharedString, assets::{Assets, icon_assets}};
/// Lazy HiDPI brand icon decoded on demand when Settings -> About is opened.
pub fn brand_icon_image() -> Arc<Image> {
    static ICON: OnceLock<Arc<Image>> = OnceLock::new();
    Arc::clone(ICON.get_or_init(|| {
        Arc::new(Image::from_bytes(ImageFormat::Png, include_bytes!("../assets/brand-icon-128.png").to_vec()))
    }))
}
icon_assets!(QollectCustomIcons, [
    AppWindow, ArrowUpToLine, Binary, Braces, ChevronDown, ChevronLeft, ChevronRight, ChevronUp,
    ChevronsDown, CircleAlert, ClipboardPaste, Clock, Code, Database, Download,
    Expand, Eye, FileArchive, FileCode, FilePenLine, FileSpreadsheet, Image, KeyRound, Keyboard, Layers,
    LayoutGrid, Link, ListOrdered, Mail, Maximize, Maximize2, Minimize2, Music, Pencil, Pin, Plug, QrCode,
    Radar, Reply, ScanText, SearchX, SlidersHorizontal, Sparkles, SquareCheck, SquarePen,
    StickyNote, Tag, Trash, Type, Video, WandSparkles, X, ZoomIn, ZoomOut,
]);
/// Curated Lucide asset source combining Qollect's used subset with `gpui-component` default `Assets`.
#[derive(Clone, Copy, Debug, Default)]
pub struct QollectAssets;
impl AssetSource for QollectAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Ok(Some(bytes)) = QollectCustomIcons.load(path) { return Ok(Some(bytes)); }
        Assets.load(path)
    }
    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut out = QollectCustomIcons.list(path)?; out.extend(Assets.list(path)?); Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::QollectAssets;
    use crate::preview::transform_rule_icon;
    use crate::settings::SettingsTab;
    use crate::theme::MacHudPalette;
    use gpui_kit::AssetSource;
    use qollect_presenter::{ALL_TRANSFORM_RULES, file_icon_for_ext};
    use std::collections::BTreeSet;
    use std::path::{Path, PathBuf};

    fn assert_icon(name: &str) {
        let path = format!("icons/{name}.svg");
        let loaded = QollectAssets.load(&path).unwrap_or_else(|e| panic!("failed to load {path}: {e}"));
        assert!(loaded.is_some_and(|b| !b.is_empty()), "missing bundled icon asset: {path}");
    }

    fn collect_rs(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read dir") {
            let p = entry.expect("dir entry").path();
            if p.is_dir() {
                collect_rs(&p, out);
            } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
                out.push(p);
            }
        }
    }

    #[test]
    fn curated_assets_cover_every_used_lucide_icon() {
        for (item_type, lang) in [
            ("text", None),
            ("image", None),
            ("link", None),
            ("file", None),
            ("text", Some("json")),
        ] {
            assert_icon(MacHudPalette::type_icon_name(item_type, lang));
        }
        for rule in ALL_TRANSFORM_RULES {
            assert_icon(transform_rule_icon(*rule));
        }
        for ext in [None, Some("png"), Some("mp3"), Some("mp4"), Some("zip"), Some("xlsx"), Some("json"), Some("rs"), Some("txt")] {
            assert_icon(file_icon_for_ext(ext, false));
        }
        assert_icon(file_icon_for_ext(None, true));
        for (_, icon) in SettingsTab::ALL {
            assert_icon(icon);
        }
        for extra in [
            "arrow-left", "arrow-up", "binary", "bot", "braces", "check",
            "chevrons-down", "circle-alert", "clipboard-paste", "clock", "code", "copy",
            "database", "download", "ellipsis", "expand", "external-link", "file",
            "file-archive", "file-code", "file-pen-line", "file-spreadsheet", "file-text",
            "folder", "folder-open", "globe", "image", "inbox", "info", "key-round",
            "keyboard", "layers", "layout-grid", "link", "list-ordered", "loader-circle",
            "mail", "maximize-2", "minimize-2", "music", "palette", "pencil", "pin",
            "plug", "plus", "qr-code", "radar", "scan-text", "search", "search-x",
            "settings", "sliders-horizontal", "sparkles", "square-check", "square-pen",
            "star", "sticky-note", "tag", "trash", "type", "video", "wand-sparkles",
            "x", "zoom-in", "zoom-out",
        ] {
            assert_icon(extra);
        }

        // Scan every `lucide_icon("...")` literal in production sources.
        let src_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        collect_rs(&src_dir, &mut files);
        let mut scanned = BTreeSet::new();
        for file in files {
            let raw = std::fs::read_to_string(&file).expect("read rs");
            let prod = raw.split("#[cfg(test)]").next().unwrap_or(&raw);
            let mut rest = prod;
            while let Some(idx) = rest.find("lucide_icon(\"") {
                rest = &rest[idx + "lucide_icon(\"".len()..];
                if let Some(end) = rest.find('"') {
                    let name = &rest[..end];
                    if !name.is_empty() {
                        scanned.insert(name.to_string());
                    }
                    rest = &rest[end + 1..];
                } else {
                    break;
                }
            }
        }
        assert!(!scanned.is_empty());
        for name in scanned {
            assert_icon(&name);
        }
    }
}
