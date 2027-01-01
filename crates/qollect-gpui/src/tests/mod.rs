use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use gpui_kit::base::Root;
use gpui_kit::{AppContext as _, Entity, TestAppContext, WindowHandle, px, size};
use parking_lot::Mutex;
use qollect_core::ai::AIConfig;
use qollect_core::core::clipboard_manager::ClipboardManager;
use qollect_core::core::models::{ClipboardContent, ClipboardItem, WindowMetadata};
use qollect_core::platform::clipboard_trait::{
    ClipboardCallback, ClipboardError, PlatformClipboard,
};
use qollect_core::repository::clipboard_repo::ClipboardRepository;
use qollect_core::repository::config_repo::ConfigRepository;
use qollect_presenter::{PresenterAction, PresenterEventBridge, QollectPresenter};

use crate::host::HudShellHost;
use crate::hud_view::QollectHudView;
use crate::keymap::register_hud_keybindings;

mod firewall;
mod hud;
mod preview_cards;
mod theme_and_settings;

pub(super) const REAL_32X32_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52, 0x00, 0x00, 0x00, 0x20, 0x00, 0x00, 0x00, 0x20, 0x08, 0x06, 0x00, 0x00, 0x00, 0x73, 0x7a, 0x7a, 0xf4, 0x00, 0x00, 0x00, 0x2d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0xed, 0xce, 0x31, 0x01, 0x00, 0x00, 0x04, 0x00, 0x30, 0x9c, 0x72, 0xeb, 0x4d, 0x0c, 0xcf, 0x96, 0x60, 0xd9, 0xb3, 0x1b, 0x8f, 0x2a, 0x9e, 0x09, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x1c, 0x20, 0x1a, 0x02, 0xcc, 0x17, 0x64, 0xb4, 0xf8, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82
];

pub(super) fn ensure_tokio_reactor() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("build shared test tokio runtime")
    });
    qollect_core::async_rt::init_runtime_handle(rt.handle().clone());
    rt
}

#[derive(Default)]
pub(super) struct RecordingClipboard {
    written: Mutex<Vec<String>>,
}

impl RecordingClipboard {
    pub(super) fn take_written(&self) -> Vec<String> {
        std::mem::take(&mut *self.written.lock())
    }
}

#[async_trait]
impl PlatformClipboard for RecordingClipboard {
    fn register_listener(&self, _callback: ClipboardCallback) -> Result<(), ClipboardError> {
        Ok(())
    }

    async fn get_content(&self) -> Result<ClipboardContent, ClipboardError> {
        Ok(ClipboardContent::Text(String::new()))
    }

    async fn set_content(&self, content: ClipboardContent) -> Result<(), ClipboardError> {
        self.written.lock().push(content.to_string());
        Ok(())
    }

    fn get_active_window_info(&self) -> Result<WindowMetadata, ClipboardError> {
        Ok(WindowMetadata {
            source_app: "gpui-test".to_string(),
            window_title: "GPUI Headless Window".to_string(),
            source_url: None,
            is_self: false,
        })
    }

    async fn clear(&self) -> Result<(), ClipboardError> {
        self.written.lock().clear();
        Ok(())
    }
}

/// Deterministic shell host recorder for headless `#[gpui_kit::test]` UI integration tests.
pub(super) struct RecordingShellHost {
    visible: AtomicBool,
    always_on_top: AtomicBool,
    exit_requested: AtomicBool,
    native_resize_enabled: AtomicBool,
    show_count: AtomicUsize,
    hide_count: AtomicUsize,
    auto_paste_count: AtomicUsize,
    events: Mutex<Vec<&'static str>>,
    native_resizes: Mutex<Vec<(f32, f32)>>,
    target_sizes: Mutex<Vec<(f32, f32)>>,
    native_resize_hook: Mutex<Option<Box<dyn Fn(f32, f32) + Send + Sync>>>,
}

impl Default for RecordingShellHost {
    fn default() -> Self {
        Self {
            visible: AtomicBool::new(true), always_on_top: AtomicBool::new(false),
            exit_requested: AtomicBool::new(false), native_resize_enabled: AtomicBool::new(false),
            show_count: AtomicUsize::new(0), hide_count: AtomicUsize::new(0),
            auto_paste_count: AtomicUsize::new(0), events: Mutex::new(Vec::new()),
            native_resizes: Mutex::new(Vec::new()), target_sizes: Mutex::new(Vec::new()),
            native_resize_hook: Mutex::new(None),
        }
    }
}

impl RecordingShellHost {
    pub(super) fn with_initial_visibility(visible: bool) -> Arc<Self> {
        let host = Self::default();
        host.visible.store(visible, Ordering::SeqCst);
        Arc::new(host)
    }
    pub(super) fn enable_native_resize_with_hook(&self, hook: impl Fn(f32, f32) + Send + Sync + 'static) {
        *self.native_resize_hook.lock() = Some(Box::new(hook));
        self.native_resize_enabled.store(true, Ordering::SeqCst);
    }
    pub(super) fn native_resizes(&self) -> Vec<(f32, f32)> {
        self.native_resizes.lock().clone()
    }
    pub(super) fn target_sizes(&self) -> Vec<(f32, f32)> {
        self.target_sizes.lock().clone()
    }
    pub(super) fn show_count(&self) -> usize { self.show_count.load(Ordering::SeqCst) }
    pub(super) fn hide_count(&self) -> usize { self.hide_count.load(Ordering::SeqCst) }
    pub(super) fn auto_paste_count(&self) -> usize { self.auto_paste_count.load(Ordering::SeqCst) }
    pub(super) fn take_events(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.events.lock())
    }
}

impl HudShellHost for RecordingShellHost {
    fn on_show_window(&self) { self.visible.store(true, Ordering::SeqCst); self.show_count.fetch_add(1, Ordering::SeqCst); }
    fn on_hide_window(&self) {
        self.visible.store(false, Ordering::SeqCst);
        self.hide_count.fetch_add(1, Ordering::SeqCst);
        self.events.lock().push("hide");
    }
    fn on_prepare_foreground_auto_paste(&self) {
        self.events.lock().push("prepare_auto_paste");
    }
    fn on_trigger_foreground_auto_paste(&self) {
        self.auto_paste_count.fetch_add(1, Ordering::SeqCst);
        self.events.lock().push("trigger_auto_paste");
    }
    fn set_always_on_top(&self, on: bool) { self.always_on_top.store(on, Ordering::SeqCst); }
    fn is_always_on_top(&self) -> bool { self.always_on_top.load(Ordering::SeqCst) }
    fn update_target_logical_size(&self, logical_w: f32, logical_h: f32) {
        self.target_sizes.lock().push((logical_w, logical_h));
    }
    fn supports_native_resize(&self) -> bool { self.native_resize_enabled.load(Ordering::SeqCst) }
    fn resize_and_clamp_native(&self, logical_w: f32, logical_h: f32) -> bool {
        if !self.native_resize_enabled.load(Ordering::SeqCst) {
            return false;
        }
        self.native_resizes.lock().push((logical_w, logical_h));
        if let Some(ref hook) = *self.native_resize_hook.lock() {
            hook(logical_w, logical_h);
        }
        true
    }
    fn is_window_visible(&self) -> bool { self.visible.load(Ordering::SeqCst) }
    fn is_exit_requested(&self) -> bool { self.exit_requested.load(Ordering::SeqCst) }
    fn request_exit(&self) { self.exit_requested.store(true, Ordering::SeqCst); }
}

pub(super) struct UiTestRig {
    pub(super) temp_dir: PathBuf,
    pub(super) clipboard: Arc<RecordingClipboard>,
    pub(super) shell_host: Arc<RecordingShellHost>,
    pub(super) manager: Arc<ClipboardManager>,
    pub(super) presenter: Arc<QollectPresenter>,
}

impl Drop for UiTestRig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.temp_dir);
    }
}

pub(super) fn build_populated_rig_with_visibility(initial_visible: bool) -> UiTestRig {
    let rt = ensure_tokio_reactor();
    let temp_dir = std::env::temp_dir().join(format!(
        "qollect-gpui-headless-test-{}",
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&temp_dir).expect("create temp test dir");
    let db_path = temp_dir.join("gpui_test.db");

    let clipboard = Arc::new(RecordingClipboard::default());
    let shell_host = RecordingShellHost::with_initial_visibility(initial_visible);

    let (manager, presenter) = rt.block_on(async {
        let repo = ClipboardRepository::new(db_path)
            .await
            .expect("init clipboard repo");
        let config_repo = Arc::new(ConfigRepository::new(repo.pool().clone()));
        config_repo.init_table().await.expect("init config table");

        let bridge = PresenterEventBridge::new();
        let manager = Arc::new(ClipboardManager::new(
            clipboard.clone(),
            repo,
            config_repo,
            temp_dir.clone(),
            Arc::new(Mutex::new(AIConfig::default())),
            Arc::new(Mutex::new(None)),
            bridge.as_event_sink(),
        ));

        let fixed_now = 1_775_100_000;
        let meta = WindowMetadata {
            source_app: "WeChat".to_string(),
            window_title: "研发群".to_string(),
            source_url: None,
            is_self: false,
        };

        let mut item_fav = ClipboardItem::new_text("#34C759".to_string(), meta.clone());
        item_fav.created_at = fixed_now - 120;
        item_fav.updated_at = fixed_now - 120;
        item_fav.is_favorite = true;
        manager.insert_item(&item_fav).await.expect("insert fav");

        let mut item_otp = ClipboardItem::new_text(
            "【钉钉】登录验证码 839204，5分钟内有效".to_string(),
            meta,
        );
        item_otp.created_at = fixed_now - 30;
        item_otp.updated_at = fixed_now - 30;
        manager.insert_item(&item_otp).await.expect("insert otp");

        let presenter =
            QollectPresenter::with_clock(Arc::clone(&manager), Arc::new(move || fixed_now));
        bridge.bind(&presenter);
        presenter
            .dispatch(PresenterAction::Initialize)
            .await
            .expect("initialize presenter");
        presenter
            .dispatch(PresenterAction::SetPanelVisible(initial_visible))
            .await
            .expect("set panel visible");
        (manager, presenter)
    });

    UiTestRig {
        temp_dir,
        clipboard,
        shell_host,
        manager,
        presenter,
    }
}

pub(super) fn mount_hud_window(
    cx: &mut TestAppContext,
    presenter: Arc<QollectPresenter>,
    shell_host: Arc<RecordingShellHost>,
) -> (WindowHandle<Root>, Entity<QollectHudView>) {
    cx.executor().allow_parking();
    cx.update(|cx| {
        gpui_kit::init(cx);
        register_hud_keybindings(cx);
    });
    let mut hud_entity = None;
    let window = cx.open_window(size(px(880.), px(620.)), |window, cx| {
        let view = cx.new(|cx| QollectHudView::new(presenter, shell_host, window, cx));
        hud_entity = Some(view.clone());
        Root::new(view, window, cx)
    });
    (window, hud_entity.expect("mounted QollectHudView"))
}
