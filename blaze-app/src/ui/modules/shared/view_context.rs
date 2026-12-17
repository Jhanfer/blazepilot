use std::sync::Arc;

use crate::{
    core::bootstrap::Translate,
    ui::themes::platform::{palette::SectionPalette, structs::BlazeAppTheme},
};

#[derive(Clone)]
pub struct ViewContext {
    pub theme: Arc<BlazeAppTheme>,
    pub palette: SectionPalette,
    pub i18n: Arc<dyn Translate>,
}
