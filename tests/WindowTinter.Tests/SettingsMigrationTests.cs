using Xunit;

namespace WindowTinter.Tests
{
    /// <summary>存量配置的解析与迁移（Settings.Parse，不读写磁盘）。</summary>
    public class SettingsMigrationTests
    {
        [Fact]
        public void Parse_EmptyOrBrokenJson_FallsBackToDefaults()
        {
            var s = Settings.Parse("{ this is not json", out bool needsSave);
            Assert.Equal(50, s.BackgroundAlpha);
            Assert.Equal(14, s.CornerRadius);
            Assert.Equal(23, s.CornerOuter);
            Assert.Empty(s.Targets);
            Assert.False(needsSave);

            var empty = Settings.Parse(null, out bool emptySave);
            Assert.True(empty.Enabled);
            Assert.False(emptySave);
        }

        [Fact]
        public void Parse_LegacySingleTarget_MigratesToTargetListAndStripsExe()
        {
            const string json = @"{
  ""TargetProcessName"": ""notepad.exe"",
  ""TargetWindowTitle"": ""无标题 - 记事本"",
  ""BackgroundAlpha"": 200
}";

            var s = Settings.Parse(json, out bool needsSave);

            var t = Assert.Single(s.Targets);
            Assert.Equal("notepad", t.ProcessName);
            Assert.Equal("无标题 - 记事本", t.WindowTitle);
            Assert.Equal(78, s.BackgroundAlpha);   // 旧的 0-255 口径折成 0-100
            Assert.Equal("", s.TargetProcessName);
            Assert.True(needsSave);                // 迁移过就必须回写，否则下次启动又迁一遍
        }

        [Fact]
        public void Parse_LegacyUnifiedFlagsFalse_MarksCardCustomized()
        {
            const string json = @"{
  ""BackgroundAlpha"": 50,
  ""CornerRadius"": 14,
  ""GlobalTransparency"": false,
  ""GlobalCornerRadius"": true,
  ""Targets"": [ { ""ProcessName"": ""Code"", ""BackgroundAlpha"": 70, ""CornerRadius"": 20 } ]
}";

            var s = Settings.Parse(json, out _);

            var t = Assert.Single(s.Targets);
            Assert.True(t.IsCustomized);
            Assert.Equal(70, t.BackgroundAlpha);   // 旧开关 false = 当时按单卡值生效，保留
            Assert.Equal(14, t.CornerRadius);      // 旧开关 true = 当时按全局值生效，写回全局值
        }

        [Fact]
        public void Parse_LegacyUnifiedFlagsMissing_KeepsCardsFollowingGlobal()
        {
            const string json = @"{
  ""BackgroundAlpha"": 30,
  ""CornerRadius"": 18,
  ""Targets"": [ { ""ProcessName"": ""Weixin"" } ]
}";

            var s = Settings.Parse(json, out bool needsSave);

            var t = Assert.Single(s.Targets);
            Assert.False(t.IsCustomized);
            Assert.False(needsSave);               // 现代配置不需要回写
        }

        [Fact]
        public void Parse_DebugCornerSection_PromotesToFormalFieldsAndClears()
        {
            const string json = @"{
  ""DebugCorner"": { ""OuterRadius"": 30, ""FrameRadius"": 18, ""ClipRadius"": 17, ""BorderInset"": 2 }
}";

            var s = Settings.Parse(json, out bool needsSave);

            Assert.Equal(30, s.CornerOuter);
            Assert.Equal(18, s.CornerFrame);
            Assert.Equal(17, s.CornerClip);
            Assert.Equal(2, s.CornerInset);
            Assert.Null(s.DebugCorner);
            Assert.True(needsSave);
        }

        [Fact]
        public void Parse_DuplicateTargets_DedupedAndNeedsSave()
        {
            const string json = @"{
  ""Targets"": [
    { ""ProcessName"": ""Weixin"", ""WindowTitle"": ""微信"" },
    { ""ProcessName"": ""weixin"", ""WindowTitle"": ""微信"" },
    { ""ProcessName"": ""Weixin"", ""WindowTitle"": ""文件传输助手"" }
  ]
}";

            var s = Settings.Parse(json, out bool needsSave);

            // 重复条目会让第二张卡永远「待激活」：解析期去重，保留语义上不同的条目
            Assert.Equal(2, s.Targets.Count);
            Assert.True(needsSave);
        }

        [Fact]
        public void Parse_OutOfRangeValues_AreClamped()
        {
            const string json = @"{
  ""CornerOuter"": 99,
  ""CornerFrame"": -3,
  ""CornerClip"": 40,
  ""CornerInset"": 9,
  ""CardsPerRow"": 5
}";

            var s = Settings.Parse(json, out _);

            Assert.Equal(32, s.CornerOuter);
            Assert.Equal(0, s.CornerFrame);
            Assert.Equal(32, s.CornerClip);
            Assert.Equal(6, s.CornerInset);
            Assert.Equal(1, s.CardsPerRow);
        }
    }
}
