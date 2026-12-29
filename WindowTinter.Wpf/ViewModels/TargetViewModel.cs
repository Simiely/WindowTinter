using System;
using System.Windows;
using System.Windows.Media;

namespace WindowTinter.ViewModels
{
    /// <summary>
    /// 单目标卡片 VM。
    /// 只暴露语义状态（生效 / 未找到 / 暂停 / 刷新中），不产出颜色——颜色由 XAML 按 StateTone 触发选择。
    /// </summary>
    internal class TargetViewModel : ObservableObject
    {
        private readonly MainViewModel _owner;

        public TargetInfo Info { get; }
        private TargetEntry _entry;
        public TargetEntry Entry
        {
            get => _entry;
            private set => SetProperty(ref _entry, value);
        }

        public TargetViewModel(MainViewModel owner, TargetInfo info)
        {
            _owner = owner;
            Info = info;
            SelectCommand = new RelayCommand(() => _owner.SelectTarget(this));
        }

        // ── 状态派生（XAML 据 StateTone 选色）──
        public bool IsPending => Entry == null;
        public bool IsSelected => _owner.SelectedTarget == this;

        /// <summary>单卡启用开关（双向绑定卡片右侧的 32×20 开关）。与全局总闸分层。</summary>
        public bool IsEnabled
        {
            get => Info.Enabled;
            set => _owner.SetTargetEnabled(this, value);
        }

        public bool IsDisabled => !Info.Enabled;
        public Visibility DisabledVisible => Info.Enabled ? Visibility.Collapsed : Visibility.Visible;

        /// <summary>ok = 已绑定生效；warn = 窗口未找到；off = 全局暂停或本卡已停用。</summary>
        public string StateTone => !_owner.IsEnabled || !Info.Enabled ? "off" : IsPending ? "warn" : "ok";

        // ── 文案：标题优先级 = 窗口标题 > 进程名；别名单独放副标题 ──
        public string DisplayName => Info.ToString();
        public string WindowName
        {
            get
            {
                if (!string.IsNullOrWhiteSpace(Info.WindowTitle)) return Info.WindowTitle;
                if (!string.IsNullOrWhiteSpace(Info.ProcessName)) return Info.ProcessName;
                return "未命名窗口";
            }
        }
        public string AliasText => Info.Alias ?? "";
        public bool HasAlias => !string.IsNullOrEmpty(Info.Alias);

        // ── 副行：暗度 / 圆角（取该目标生效值，文本在 VM 内拼装，不涉及颜色）──
        public string AlphaText => $"暗度 {_owner.EffectiveAlpha(Info)}%";
        public string CornerText => _owner.EffectiveCorner(Info) == 0 ? "直角" : $"圆角 {_owner.EffectiveCorner(Info)}px";
        public string MetaSuffix => $"{AlphaText} · {CornerText}";
        /// <summary>副行整行文本（窄卡片下由 TextBlock 单行省略，避免横向溢出）。</summary>
        public string MetaLine => HasAlias ? $"{AliasText} · {MetaSuffix}" : MetaSuffix;

        /// <summary>该卡片是否已自定义（脱离全局默认）。</summary>
        public bool IsCustomized => Info.IsCustomized;
        public Visibility CustomizedVisible => Info.IsCustomized ? Visibility.Visible : Visibility.Collapsed;

        /// <summary>卡片展开区底部：明确说明当前卡片是自定义值还是跟随全局，避免误以为在改全局。</summary>
        public string FollowStateText
        {
            get
            {
                int a = _owner.EffectiveAlpha(Info);
                int r = _owner.EffectiveCorner(Info);
                string corner = r == 0 ? "直角" : $"圆角 {r}px";
                return Info.IsCustomized
                    ? $"已自定义 · 暗度 {a}% · {corner}"
                    : $"跟随全局 · 暗度 {a}% · {corner}";
            }
        }

        // ── 快照（BitmapSource；null = 显示占位）──
        private ImageSource _shotImage;
        public ImageSource ShotImage { get => _shotImage; private set { if (SetProperty(ref _shotImage, value)) OnPropertyChanged(nameof(HasShot)); } }

        public bool HasShot => _shotImage != null;

        private bool _shotFailed;
        /// <summary>最近一次抓图失败（窗口最小化 / 受保护 / 全黑）。有旧帧时仍保留旧帧。</summary>
        public bool ShotFailed => _shotFailed;

        public string PlaceholderText => _shotFailed ? "未能抓取" : "窗口未找到";

        public void SetShotFailed(bool failed)
        {
            if (_shotFailed == failed) return;
            _shotFailed = failed;
            OnPropertyChanged(nameof(ShotFailed));
            OnPropertyChanged(nameof(PlaceholderText));
        }

        /// <summary>后台抓图路径：直接设置已 Freeze 的 BitmapSource（UI 线程调用）。</summary>
        public void SetShotSource(ImageSource src)
        {
            ShotImage = src;
        }

        /// <summary>绑定状态变化时刷新卡片外观。由 MainViewModel 统一驱动。</summary>
        public void RefreshCardVisuals()
        {
            OnPropertyChanged(nameof(MetaLine));
            OnPropertyChanged(nameof(IsPending));
            OnPropertyChanged(nameof(IsSelected));
            OnPropertyChanged(nameof(IsEnabled));
            OnPropertyChanged(nameof(IsDisabled));
            OnPropertyChanged(nameof(DisabledVisible));
            OnPropertyChanged(nameof(StateTone));
            OnPropertyChanged(nameof(DisplayName));
            OnPropertyChanged(nameof(WindowName));
            OnPropertyChanged(nameof(AliasText));
            OnPropertyChanged(nameof(HasAlias));
            OnPropertyChanged(nameof(PlaceholderText));
            OnPropertyChanged(nameof(IsCustomized));
            OnPropertyChanged(nameof(CustomizedVisible));
            OnPropertyChanged(nameof(FollowStateText));
        }

        /// <summary>暗度/圆角文案变化（全局模式或本目标被编辑时）。</summary>
        public void RefreshMeta()
        {
            OnPropertyChanged(nameof(AlphaText));
            OnPropertyChanged(nameof(CornerText));
            OnPropertyChanged(nameof(MetaSuffix));
            OnPropertyChanged(nameof(MetaLine));
            OnPropertyChanged(nameof(IsCustomized));
            OnPropertyChanged(nameof(CustomizedVisible));
            OnPropertyChanged(nameof(FollowStateText));
        }

        /// <summary>由 RebuildTargetList 调用：绑定条目变化（活跃↔待激活）。</summary>
        public void UpdateEntry(TargetEntry entry)
        {
            Entry = entry;
            RefreshCardVisuals();
        }

        // ── 行选择命令（点击 / 键盘 Enter/Space 选中该行，右侧属性面板随之切换）──
        public RelayCommand SelectCommand { get; }
    }
}
