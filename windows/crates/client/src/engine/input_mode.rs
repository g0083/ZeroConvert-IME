use crate::tsf::factory::TextServiceFactory;

use windows::Win32::UI::TextServices::{TF_LBI_ICON, TF_LBI_STATUS, TF_LBI_TOOLTIP};

use anyhow::Result;

#[derive(Default, Clone, PartialEq, Debug)]
pub enum InputMode {
    Latin,
    #[default]
    Kana,
}

impl TextServiceFactory {
    pub fn update_lang_bar(&self) -> Result<()> {
        let sink = self.lang_bar_sink.borrow().clone();
        if let Some(sink) = sink {
            let _ = unsafe { sink.OnUpdate(TF_LBI_ICON | TF_LBI_STATUS | TF_LBI_TOOLTIP) };
        }
        Ok(())
    }
}
