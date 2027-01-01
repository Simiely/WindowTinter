//! 实例作用域：集中管理跨进程/跨实例共享的系统资源命名。
//!
//! 生产实例保持既有命名（单实例互斥体、更新 staging 目录、更新互斥体）不变，
//! 演示/测试实例使用独立命名空间，避免与正式实例争用同一份全局资源。

use std::path::PathBuf;

const PRODUCTION_NAME: &str = "WindowTinter.Wpf";

#[derive(Clone, Debug)]
pub struct InstanceScope {
    name: String,
    update_root_name: String,
    update_mutex_name: String,
}

impl InstanceScope {
    /// 生产实例：与既有安装契约完全一致。
    pub fn production() -> Self {
        Self::named(PRODUCTION_NAME)
    }

    pub fn named(name: &str) -> Self {
        if name == PRODUCTION_NAME {
            return Self {
                name: name.to_string(),
                update_root_name: "WindowTinter.Update".to_string(),
                update_mutex_name: "Local\\WindowTinter.UpdateApply".to_string(),
            };
        }
        let suffix: String = name
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
            .collect();
        let update_root_name = format!("WindowTinter.Update.{}", suffix);
        let update_mutex_name = format!("Local\\{}.UpdateApply", update_root_name);
        Self {
            name: name.to_string(),
            update_root_name,
            update_mutex_name,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// 单实例互斥体名（`CreateMutexW`）。
    pub fn mutex_name(&self) -> String {
        self.name.clone()
    }

    /// 第二次启动唤起已有实例时使用的命名事件（`CreateEventW` / `OpenEventW`）。
    pub fn show_event_name(&self) -> String {
        format!("{}.ShowWindow", self.name)
    }

    /// 更新脚本/staging 的根目录：默认 `%TEMP%\<实例命名空间>`。
    pub fn update_root(&self) -> PathBuf {
        std::env::temp_dir().join(&self.update_root_name)
    }

    pub fn update_staging_dir(&self) -> PathBuf {
        self.update_root().join("staging")
    }

    /// 更新替换脚本的互斥体名（脚本内 `System.Threading.Mutex`）。
    pub fn update_mutex_name(&self) -> String {
        self.update_mutex_name.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn production_keeps_existing_contract_names() {
        let s = InstanceScope::production();
        assert_eq!(s.mutex_name(), "WindowTinter.Wpf");
        assert_eq!(s.show_event_name(), "WindowTinter.Wpf.ShowWindow");
        assert_eq!(s.update_root().file_name().unwrap().to_string_lossy(), "WindowTinter.Update");
        assert_eq!(s.update_mutex_name(), "Local\\WindowTinter.UpdateApply");
        assert!(s.update_staging_dir().ends_with("WindowTinter.Update\\staging")
            || s.update_staging_dir().ends_with("WindowTinter.Update/staging"));
    }

    #[test]
    fn named_instance_isolates_update_resources() {
        let prod = InstanceScope::production();
        let demo = InstanceScope::named("WindowTinter.UiDemo");
        assert_eq!(demo.mutex_name(), "WindowTinter.UiDemo");
        assert_eq!(demo.show_event_name(), "WindowTinter.UiDemo.ShowWindow");
        assert_ne!(demo.update_root(), prod.update_root());
        assert_ne!(demo.update_mutex_name(), prod.update_mutex_name());
        assert!(demo.update_root().file_name().unwrap().to_string_lossy().starts_with("WindowTinter.Update.WindowTinter_UiDemo"));
        assert!(demo.update_mutex_name().starts_with("Local\\WindowTinter.Update.WindowTinter_UiDemo"));
    }
}
