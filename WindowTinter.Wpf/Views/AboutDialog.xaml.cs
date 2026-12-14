using System.Diagnostics;
using System.Windows;

namespace WindowTinter.Views
{
    /// <summary>关于对话框（WPF 设计语言：深色圆角卡片 + 主色调按钮，替代原 MessageBox）。</summary>
    public partial class AboutDialog : Window
    {
        /// <summary>点了「检查更新」：由调用方在对话框关闭后再进更新流程（避免模态嵌套）。</summary>
        public bool CheckUpdatesRequested { get; private set; }

        public AboutDialog()
        {
            InitializeComponent();
            var ver = typeof(AboutDialog).Assembly.GetName().Version;
            VersionText.Text = ver != null
                ? $"暗幕 v{ver.Major}.{ver.Minor}.{ver.Build}"
                : "暗幕";
            WindowTheme.EnableDarkTitleBar(this);
        }

        private void OnCheckUpdates(object sender, RoutedEventArgs e)
        {
            CheckUpdatesRequested = true;
            Close();
        }

        private void OnOk(object sender, RoutedEventArgs e)
        {
            DialogResult = true;
            Close();
        }

        private void OnOpenGitHub(object sender, RoutedEventArgs e)
        {
            try { Process.Start("https://github.com/Simiely/WindowTinter"); } catch { }
        }
    }
}
