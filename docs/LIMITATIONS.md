# 已知限制与不支持项

> 对应版本 7.5.4。分三类：**代码里明确不支持**、**受 Windows 机制限制**、**尚未验证**。不要把「未验证」当成「支持」。

## 1. 明确不支持 / 未实现

| 项 | 现状 | 依据 |
|---|---|---|
| 桌面（图标层）压暗 | 拾取器显式排除 `Progman` / `WorkerW`；没有其它压暗桌面的入口 | `Views/WindowPickerWindow.xaml.cs` 的目标过滤 |
| 任务栏压暗 | 拾取器排除 `Shell_TrayWnd` / `Shell_SecondaryTrayWnd` | 同上 |
| 全局热键 | 没有 `RegisterHotKey`；快捷键只在主窗口有焦点时生效 | `Views/MainWindow.xaml.cs` 的 `PreviewKeyDown` |
| 主窗口外形圆角 / 阴影 / 主题切换 | 主窗固定为普通矩形不透明窗口（深色极简，无窗口圆角、无阴影 / 渐变 / 装饰动画）；不提供窗口外形调参、浅色主题 | `Views/MainWindow.xaml`、`Themes/Theme.Primitives.xaml` |
| 双列布局 | 单列虚拟化行列表 + 右侧属性面板；旧配置 `CardsPerRow` 被忽略 | `Views/MainWindow.xaml` 的 `TargetRowTemplate` |
| 安装器 / 增量更新 / 签名校验 | 在线更新只做**整包替换**（下载 zip → 校验 → 重启换 exe）；没有安装器、增量 diff 与代码签名校验 | `Services/Update/`、`Views/UpdateDialog.xaml` |
| 逐像素压暗（借用目标的分层表面做 ULW AlphaBlend） | 不做。目标窗口的 `WS_EX_LAYERED` 表面在被压暗进程之外，跨进程无法接管其位图；`UpdateLayeredWindow` 只用于自绘黑底板。压暗始终是「整窗 alpha + 底板压黑」 | `Services/EffectApplier.cs`、`Services/BlackPlate.cs` |

在线更新（7.5.4）的边界：只认**单点清单** `releases/latest/download/latest.json`，没有灰度/回滚通道；安装目录必须可写（`Program Files` 下复制会失败并回滚旧 exe）；安装前会还原所有目标窗口的 alpha / LAYERED / TOPMOST，重启后再按配置重新绑定，若重启与回滚都失败需手动解压 zip 覆盖（日志 `update\update.log`）。

## 2. 受 Windows 机制限制

- **跨完整性级别**：目标以管理员身份运行、而本程序不是时，`SetLayeredWindowAttributes` 等调用会静默失败。程序会探测并弹窗提示「以管理员身份运行」，但不会自动提权。
- **独占全屏 / D3D 独占模式**：分层窗口与 DWM 合成在全屏独占应用上通常不可见（**未验证**）。
- **目标自身是分层窗口**：程序会记录并还原其原始 alpha，不会强行移除 `WS_EX_LAYERED`；但目标若自行改写 alpha，效果可能被覆盖。
- **自绘 / 硬件合成窗口**：部分应用不响应 `SetLayeredWindowAttributes`，压暗无效（未逐一验证）。
- **Win10 无窗口圆角**：Win10 的窗口本身是直角，底板圆角会露出四角底色，建议把「圆角半径」设为 0。
- **受保护进程 / UWP**：快照 `PrintWindow` 可能失败，目标行显示占位；压暗是否生效未验证。
- **最小化动画期间**：靠 250ms 抑制窗口 + 500ms 轮询兜底，极端情况下仍可能有一帧闪烁（未做逐帧验证）。

## 3. 尚未验证（明确标注）

- **高 DPI 单屏（100% / 125% / 150% / 175% 已实测；200% 本机不可达）**：4070S-vm（Win11 IoT LTSC 24H2 / 1920×1080 / 任务栏在左 77px / VMware SVGA 3D）用 `DisplayConfigSetDeviceInfo` 实时切换缩放并恢复后实测：主窗按 DPI 正常缩放并在工作区内居中；底板与 DWM 可见边界逐像素对齐（`PerMonitorV2`，底板 DPI=120/144/168）；底板圆角按显示器 DPI 换算为物理像素（`ceil(R*dpi/96)`，P4 修复）；拾取器全屏覆盖虚拟屏且高亮框与目标对齐；最大化可见区恒等于工作区；保存的 780×700 DIP 窗口在 150%/175% 恢复时钳回工作区（P4 修复）。**200% 不可达**：本机 1080p 的 `DISPLAYCONFIG_SOURCE_DPI_SCALE_GET maxScaleRel=3`（最高 175%），200% 行为未实测；1080p@200%（若存在）工作区仅 540 DIP 高，小于主窗 `MinHeight=560`，窗口仍可能溢出（理论推断，未实测）。
- **混合 DPI 多屏 / 跨屏拖动**：manifest 声明 `PerMonitorV2`，底板吞 `WM_DPICHANGED`；**本 VM 只有单显示器**（`QueryDisplayConfig` 活动路径=1，无第二虚拟屏），跨不同缩放率显示器拖动、副屏最大化钳制、副屏恢复位置**未实测**。单屏内已实测的替代覆盖：实时 DPI 切换（会向窗口发 `WM_DPICHANGED`）、负坐标/右下越界目标、无边框全屏目标、虚拟桌面 cloak（`Win+Ctrl+D/F4`，`DWMWA_CLOAKED=2` 时底板隐藏、alpha 保持 127、切回恢复）、目标销毁后自动重绑、DPI 不感知目标（系统虚拟化）。
- **Windows 10 下的高 DPI**：仅在 Win11 IoT LTSC 24H2 实测；最大化和圆角在 Win10 的差异未测。
- **有目标 / 多目标运行时的 CPU 与内存**：P1/P3 在 4070S-vm（非干净环境）测过 1/3/5 目标与 40 目标列表的短时资源（见 `PERFORMANCE.md` §8–§10），**未做干净环境与长时间复测**。
- **长时间驻留的内存增长**：未做 24h+ soak 测试。
- **高对比度主题、屏幕阅读器、键盘全流程无障碍**：未验证。
- **ARM64 / .NET 8 运行时**：只声明与测试 x64 + .NET 10 Desktop Runtime。
- **非中文系统语言**：界面为中文硬编码，未做本地化。
- **Windows 10 与 Windows 11 的差异**：主要在 Win10 最大化钳制与圆角硬边上做过处理，Win10 全量回归未做。

## 4. 配置与部署相关

- exe 放在**只读目录**（如 `Program Files`、只读共享盘）时，`Settings.Save()` 静默失败 → 设置不持久化；不弹错误。
- 便携盘拔出后配置丢失属于预期（配置不在用户目录）。
- 升级不删除旧 `settings.json`；新版本会自动迁移旧格式。**降级到旧版本**可能导致新字段被忽略或丢失（旧版序列化只写自己的字段），升级前建议备份配置。
- 未做数字签名，SmartScreen 会拦截首次运行。
