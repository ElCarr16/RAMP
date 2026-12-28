use serde::{Deserialize, Serialize};

#[derive(PartialEq, Eq, Clone, Copy, Serialize, Deserialize, Debug, Default)]
pub enum AppLanguage {
    #[default]
    Indonesian,
    English,
}

impl AppLanguage {
    pub const ALL: [AppLanguage; 2] = [AppLanguage::Indonesian, AppLanguage::English];

    pub fn native_name(&self) -> &'static str {
        match self {
            AppLanguage::Indonesian => "Bahasa Indonesia",
            AppLanguage::English => "English",
        }
    }
}

#[inline]
pub const fn tr(lang: AppLanguage, id: &'static str, en: &'static str) -> &'static str {
    match lang {
        AppLanguage::Indonesian => id,
        AppLanguage::English => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_language_and_tr_helper() {
        assert_eq!(AppLanguage::default(), AppLanguage::Indonesian);
        assert_eq!(tr(AppLanguage::Indonesian, "Halo", "Hello"), "Halo");
        assert_eq!(tr(AppLanguage::English, "Halo", "Hello"), "Hello");
    }
}
