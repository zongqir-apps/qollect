pub mod ai_modal;
pub mod context_menu;
pub mod email_modal; // [CORE MANDATORY FEATURE — DO NOT REMOVE]
pub mod file_preview;
pub mod lightbox_modal;
pub mod multi_select_bar;
pub mod primitives;
pub mod share_modal;
pub mod tag_modal;

pub use ai_modal::{AiModalEvent, AiModalState, render_ai_modal};
pub use email_modal::{EmailModalEvent, EmailModalState, render_email_modal};
pub use file_preview::{FilePreviewAction, render_file_preview_stage};
pub use lightbox_modal::{
    LightboxEvent, LightboxLocalOutcome, LightboxState, zoom_delta_from_scroll,
};
pub(crate) use lightbox_modal::render_lightbox_modal;
pub use multi_select_bar::{MultiSelectBarEvent, render_multi_select_bar};
pub use primitives::{
    field_input_box, modal_backdrop, modal_card, modal_card_max_height, modal_close_btn,
    modal_header,
};
pub use share_modal::{ShareModalEvent, ShareModalPhase, ShareModalState, render_share_modal};
pub use tag_modal::{
    TagFilterEvent, TagPickerEvent, TagPickerState, parse_display_tag, render_tag_filter_panel,
    render_tag_picker_modal,
};
