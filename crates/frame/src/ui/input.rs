pub use runtime_contracts::ui::UiBindRequest as UiBindRequestValue;
pub type UiBindRequest = crate::FrameMessage<UiBindRequestValue>;
pub type UiBindingCapture = crate::FrameValue<runtime_contracts::ui::UiBindingCapture>;
