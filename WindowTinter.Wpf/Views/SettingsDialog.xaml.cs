using System;
using System.Windows;
using System.Windows.Input;
using System.Windows.Threading;
using WindowTinter.ViewModels;

namespace WindowTinter.Views
{
    /// <summary>全局默认参数面板（设计稿 D）。DataContext = MainViewModel。</summary>
    public partial class SettingsDialog : Window
    {
        public SettingsDialog()
        {
            InitializeComponent();
        }

        private void OnCloseClick(object sender, RoutedEventArgs e) => Close();

        /// <summary>
        /// 底栏「检查更新」：先关掉设置面板，再开更新对话框——两层模态叠在一起会让
        /// 更新窗口被压在设置面板后面（设置面板 Owner 是主窗，不是更新窗）。
        /// </summary>
        private void OnCheckUpdatesClick(object sender, RoutedEventArgs e)
        {
            var vm = DataContext as MainViewModel;
            Close();
            if (vm == null) return;
            Dispatcher.BeginInvoke(new Action(() => vm.CheckUpdatesCommand.Execute(null)),
                DispatcherPriority.Background);
        }

        private void OnHeaderDrag(object sender, MouseButtonEventArgs e)
        {
            if (e.ButtonState == MouseButtonState.Pressed) DragMove();
        }
    }
}
