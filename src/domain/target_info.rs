use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}
fn default_alpha() -> i32 {
    50
}
fn default_corner() -> i32 {
    14
}

/// 一个目标窗口的持久化标识信息；HWND 不持久化，按进程名 + 标题/类名重新查找
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TargetInfo {
    pub process_name: String,
    pub window_title: String,
    pub window_class: String,
    pub alias: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    pub is_customized: bool,
    #[serde(default = "default_alpha")]
    pub background_alpha: i32,
    #[serde(default = "default_corner")]
    pub corner_radius: i32,
    /// 单卡黑底板是否已自定义（false = 跟随全局 settings.backdrop_black_plate）
    pub backdrop_customized: bool,
    /// 单卡黑底板自定义开关值（仅在 backdrop_customized == true 时生效）
    pub backdrop_black_plate: bool,
}

impl Default for TargetInfo {
    fn default() -> Self {
        Self {
            process_name: String::new(),
            window_title: String::new(),
            window_class: String::new(),
            alias: String::new(),
            enabled: true,
            is_customized: false,
            background_alpha: 50,
            corner_radius: 14,
            backdrop_customized: false,
            backdrop_black_plate: true,
        }
    }
}

impl TargetInfo {
    pub fn new(process_name: &str, window_title: &str, window_class: &str) -> Self {
        Self {
            process_name: process_name.to_string(),
            window_title: window_title.to_string(),
            window_class: window_class.to_string(),
            ..Default::default()
        }
    }

    pub fn display_name(&self) -> &str {
        if !self.alias.is_empty() {
            &self.alias
        } else if !self.window_title.is_empty() {
            &self.window_title
        } else {
            &self.process_name
        }
    }

    /// 身份判定：进程 + 标题（忽略大小写）；类名仅双方非空时参与
    pub fn same_identity(&self, other: &Self) -> bool {
        self.process_name.eq_ignore_ascii_case(&other.process_name)
            && self.window_title.eq_ignore_ascii_case(&other.window_title)
            && (self.window_class.is_empty()
                || other.window_class.is_empty()
                || self.window_class.eq_ignore_ascii_case(&other.window_class))
    }

    /// 与 same_identity 兼容的哈希键：只用进程 + 标题（小写）
    pub fn identity_key(&self) -> (String, String) {
        (
            self.process_name.to_lowercase(),
            self.window_title.to_lowercase(),
        )
    }
}
