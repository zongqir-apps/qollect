use std::path::PathBuf;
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

use crate::host::RecordingShellHost;
use crate::hud_view::QollectHudView;
use crate::keymap::register_hud_keybindings;

mod firewall;
mod hud;
mod theme_and_settings;

pub(super) const REAL_32X32_PNG: &[u8] =
    include_bytes!("../../../qollect-host/assets/icon-32x32.png");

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
