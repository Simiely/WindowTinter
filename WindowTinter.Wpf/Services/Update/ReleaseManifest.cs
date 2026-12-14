using System;
using System.Collections.Generic;
using System.Text.Json;

namespace WindowTinter.Update
{
    /// <summary>清单里一个平台条目的下载信息：url 是直链，mirrors 只是国内加速的备用源。</summary>
    internal sealed class ReleaseAsset
    {
        public ReleaseAsset(string url, long size, string sha256, IReadOnlyList<string> mirrors)
        {
            Url = url;
            Size = size;
            Sha256 = sha256;
            Mirrors = mirrors;
        }

        public string Url { get; }
        public long Size { get; }
        public string Sha256 { get; }
        public IReadOnlyList<string> Mirrors { get; }
    }

    /// <summary>一次可更新的发布信息，只保留客户端真正用得到的字段。</summary>
    internal sealed class ReleaseInfo
    {
        public ReleaseInfo(string app, string version, string minVersion, string notes, string publishedAt, ReleaseAsset windows)
        {
            App = app;
            Version = version;
            MinVersion = minVersion;
            Notes = notes;
            PublishedAt = publishedAt;
            Windows = windows;
        }

        public string App { get; }
        public string Version { get; }
        public string MinVersion { get; }
        public string Notes { get; }
        public string PublishedAt { get; }
        public ReleaseAsset Windows { get; }
    }

    /// <summary>
    /// 纯数字版本比较：1.9 &lt; 1.10，缺段按 0，忽略 v 前缀和 +build / -preview 后缀。
    /// 与发布端的语义保持一致，不引入 NuGet 版本依赖。
    /// </summary>
    internal static class VersionOrder
    {
        public static bool IsNewer(string candidate, string current)
        {
            var a = Segments(candidate);
            var b = Segments(current);
            if (a.Count == 0 || b.Count == 0) return false;

            int length = Math.Max(a.Count, b.Count);
            for (int i = 0; i < length; i++)
            {
                int left = i < a.Count ? a[i] : 0;
                int right = i < b.Count ? b[i] : 0;
                if (left != right) return left > right;
            }
            return false;
        }

        public static bool Same(string left, string right) => !IsNewer(left, right) && !IsNewer(right, left);

        private static List<int> Segments(string text)
        {
            var result = new List<int>();
            if (string.IsNullOrWhiteSpace(text)) return result;

            string head = text.Trim();
            if (head.Length > 0 && (head[0] == 'v' || head[0] == 'V')) head = head.Substring(1);
            int cut = head.IndexOfAny(new[] { '+', '-' });
            if (cut >= 0) head = head.Substring(0, cut);

            foreach (string piece in head.Split(new[] { '.' }, StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                int number;
                if (!int.TryParse(piece, out number)) return new List<int>();
                result.Add(number);
            }
            return result;
        }
    }

    /// <summary>
    /// 解析 latest.json。按 schema 2 读取 platforms.windows-x86_64，
    /// 找不到时退回 assets 数组第一个带 url 的条目，兼容早期清单。
    /// </summary>
    internal static class ReleaseManifest
    {
        private const string WindowsKey = "windows-x86_64";

        public static ReleaseInfo Parse(string json)
        {
            if (string.IsNullOrWhiteSpace(json))
                throw new FormatException("清单内容为空");

            using var doc = JsonDocument.Parse(json);
            var root = doc.RootElement;
            if (root.ValueKind != JsonValueKind.Object)
                throw new FormatException("清单不是 JSON 对象");

            string version = ReadString(root, "version").Trim();
            if (version.Length == 0)
                throw new FormatException("清单缺少 version 字段");

            var asset = ReadPlatform(root) ?? ReadFirstAsset(root);
            if (asset == null || asset.Url.Length == 0)
                throw new FormatException("清单缺少可用的 Windows 下载项");

            return new ReleaseInfo(
                ReadString(root, "app"),
                version,
                ReadString(root, "min_version"),
                ReadString(root, "notes"),
                ReadString(root, "pub_date"),
                asset);
        }

        private static ReleaseAsset ReadPlatform(JsonElement root)
        {
            JsonElement platforms;
            if (!root.TryGetProperty("platforms", out platforms) ||
                platforms.ValueKind != JsonValueKind.Object)
                return null;

            JsonElement entry;
            if (!platforms.TryGetProperty(WindowsKey, out entry) || entry.ValueKind != JsonValueKind.Object)
                return null;

            return ReadAsset(entry);
        }

        private static ReleaseAsset ReadFirstAsset(JsonElement root)
        {
            JsonElement assets;
            if (!root.TryGetProperty("assets", out assets) || assets.ValueKind != JsonValueKind.Array)
                return null;

            foreach (var element in assets.EnumerateArray())
            {
                if (element.ValueKind != JsonValueKind.Object) continue;
                var asset = ReadAsset(element);
                if (asset != null && asset.Url.Length > 0) return asset;
            }
            return null;
        }

        private static ReleaseAsset ReadAsset(JsonElement element)
        {
            string url = ReadString(element, "url").Trim();
            if (url.Length == 0) return null;

            var mirrors = new List<string>();
            JsonElement list;
            if (element.TryGetProperty("mirrors", out list) && list.ValueKind == JsonValueKind.Array)
            {
                foreach (var item in list.EnumerateArray())
                {
                    string mirror = item.ValueKind == JsonValueKind.String ? item.GetString() ?? "" : "";
                    if (mirror.Trim().Length > 0) mirrors.Add(mirror.Trim());
                }
            }

            return new ReleaseAsset(url, ReadInt64(element, "size"), ReadString(element, "sha256"), mirrors);
        }

        private static string ReadString(JsonElement element, string name)
        {
            JsonElement value;
            return element.TryGetProperty(name, out value) && value.ValueKind == JsonValueKind.String
                ? value.GetString() ?? ""
                : "";
        }

        private static long ReadInt64(JsonElement element, string name)
        {
            JsonElement value;
            long number;
            return element.TryGetProperty(name, out value) && value.TryGetInt64(out number) ? number : 0;
        }
    }
}
