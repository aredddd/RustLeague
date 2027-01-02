#!/usr/bin/env python3
"""Unit tests for tools/release/release_notes.py and tools/release/package_windows.py."""
from __future__ import annotations

import datetime as dt
import pathlib
import sys
import tempfile
import unittest
import zipfile

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))

import package_windows
import release_notes


class ExtractBilibiliIdsTests(unittest.TestCase):
    def test_common_colon_formats(self) -> None:
        cases = [
            ("观众：峡谷先锋", ["峡谷先锋"]),
            ("观众: 摸鱼打野", ["摸鱼打野"]),
            ("观众：@夜行者", ["夜行者"]),
            ("用户：提莫队长", ["提莫队长"]),
            ("用户: `亚索本索`", ["亚索本索"]),
            ("B站：快乐风男", ["快乐风男"]),
            ("B 站：暗裔剑魔", ["暗裔剑魔"]),
            ("b站: 小明同学", ["小明同学"]),
            ("B站ID：Rust玩家_01", ["Rust玩家_01"]),
            ("B 站 ID: 老玩家", ["老玩家"]),
            ("B站观众：阿木木", ["阿木木"]),
            ("B站用户：星之守护者", ["星之守护者"]),
            ("bilibili：SilverBullet", ["SilverBullet"]),
            ("Bilibili ID: 冰霜女巫", ["冰霜女巫"]),
            ("反馈用户：寒冰射手", ["寒冰射手"]),
            ("反馈观众：盖伦", ["盖伦"]),
            ("来自 B 站：诺克萨斯", ["诺克萨斯"]),
            ("来源：B站 某热心水友", ["某热心水友"]),
            ("反馈来源：B 站 @大乱斗专精", ["大乱斗专精"]),
        ]
        for body, expected in cases:
            with self.subTest(body=body):
                self.assertEqual(release_notes.extract_bilibili_ids(body), expected)

    def test_markdown_and_inline_parentheses(self) -> None:
        body = (
            "修复某问题（观众：小明）\n"
            "- **B 站**：`小红`\n"
            "> **反馈用户**：@阿强、@阿珍\n"
            "详情见下方（B站: 小明）\n"
        )
        self.assertEqual(
            release_notes.extract_bilibili_ids(body),
            ["小明", "小红", "阿强", "阿珍"],
        )

    def test_table_and_issue_form_heading(self) -> None:
        body = (
            "| 字段 | 内容 |\n"
            "| --- | --- |\n"
            "| B站观众 | 表格水友 |\n"
            "\n"
            "### B 站观众 ID\n"
            "\n"
            "表单水友\n"
        )
        self.assertEqual(
            release_notes.extract_bilibili_ids(body),
            ["表格水友", "表单水友"],
        )

    def test_no_false_positives_on_real_issue_prose(self) -> None:
        real_issues = [
            "如题，游戏结束后不能给用户点赞，只能跳出点赞环节",
            "以普通用户权限打开 RustLeague v0.6.0。\n### 复现步骤\n1. 点击按钮\n来源：GitHub 自测",
            "```text\n观众：代码块里的示例不算\n```\n用户：无\nB站：N/A\n观众：https://space.bilibili.com/123",
            "### B站观众\n\n_No response_\n",
        ]
        for body in real_issues:
            with self.subTest(body=body[:24]):
                self.assertEqual(release_notes.extract_bilibili_ids(body), [])


class ReleaseNotesRenderingTests(unittest.TestCase):
    def test_filter_and_render_with_issues_and_prs(self) -> None:
        since = dt.datetime(2026, 12, 1, 0, 0, 0, tzinfo=dt.timezone.utc)
        until = dt.datetime(2026, 12, 10, 0, 0, 0, tzinfo=dt.timezone.utc)

        raw_issues = [
            {
                "number": 10,
                "title": "修复 UAC 740 提权启动失败",
                "body": "问题详情\nB 站：峡谷老司机",
                "closed_at": "2026-12-05T10:00:00Z",
                "state_reason": "completed",
            },
            {
                "number": 11,
                "title": "不计划实现的需求",
                "body": "观众：路人甲",
                "closed_at": "2026-12-06T10:00:00Z",
                "state_reason": "not_planned",
            },
            {
                "number": 12,
                "title": "这是一个 PR 对象应被跳过",
                "body": "",
                "closed_at": "2026-12-07T10:00:00Z",
                "pull_request": {"url": "https://api.github.com/repos/a/b/pulls/12"},
            },
            {
                "number": 8,
                "title": "更早版本已关闭的问题",
                "body": "观众：历史观众",
                "closed_at": "2026-11-20T10:00:00Z",
                "state_reason": "completed",
            },
        ]
        raw_pulls = [
            {
                "number": 12,
                "title": "fix(launcher): 支持 740 错误弹 UAC",
                "body": "Fixes #10\n观众：热心测试员",
                "merged_at": "2026-12-05T09:59:00Z",
                "merge_commit_sha": "abc123",
            },
            {
                "number": 13,
                "title": "未合并关闭的 PR",
                "body": "",
                "merged_at": None,
                "merge_commit_sha": None,
            },
        ]

        issues, pulls = release_notes.filter_and_build_items(
            raw_issues,
            raw_pulls,
            since_dt=since,
            until_dt=until,
            commit_shas={"abc123"},
            pr_numbers_in_commits={12},
            issue_numbers_in_commits=set(),
        )
        self.assertEqual([i.number for i in issues], [10])
        self.assertEqual(issues[0].viewer_ids, ["峡谷老司机"])
        self.assertEqual([p.number for p in pulls], [12])
        self.assertEqual(pulls[0].viewer_ids, ["热心测试员"])

        md = release_notes.render_release_notes(
            version="v0.6.1",
            zip_sha256="deadbeef" * 8,
            issues=issues,
            pulls=pulls,
            prev_tag="v0.6.0",
            current_tag="v0.6.1",
            repo="aredddd/RustLeague",
        )
        self.assertIn("**下载**：RustLeague-0.6.1.zip，解压后双击 RustLeague.exe。", md)
        self.assertIn("**启动方式**", md)
        self.assertIn(r"`TCLS\Client.exe`", md)
        self.assertIn("**0.6.1**", md)
        self.assertIn("- #10 修复 UAC 740 提权启动失败（感谢 B 站观众：峡谷老司机）", md)
        self.assertIn("- #12 fix(launcher): 支持 740 错误弹 UAC（感谢 B 站观众：热心测试员）", md)
        self.assertIn("感谢 B 站观众的反馈与支持：峡谷老司机、热心测试员", md)
        self.assertIn("**使用前请知道**", md)
        self.assertIn("SHA-256（zip）：" + "deadbeef" * 8, md)
        self.assertIn("https://github.com/aredddd/RustLeague/compare/v0.6.0...v0.6.1", md)

    def test_fallback_to_commits_when_no_issues_or_prs(self) -> None:
        md = release_notes.render_release_notes(
            version="0.6.1",
            zip_sha256="0" * 64,
            issues=[],
            pulls=[],
            commits=["feat: 新功能", "fix: 修问题"],
        )
        self.assertIn("- feat: 新功能", md)
        self.assertIn("- fix: 修问题", md)
        self.assertNotIn("**观众致谢**", md)


class PackageWindowsTests(unittest.TestCase):
    def test_remap_order_and_encoded_rustflags(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            cargo_home = root / "cargo"
            idx_dir = cargo_home / "registry" / "src" / "index.crates.io-abc"
            idx_dir.mkdir(parents=True)
            repo = root / "repo"
            repo.mkdir()
            sysroot = root / "sysroot"

            pairs = package_windows.build_remap_pairs(
                repo=repo,
                userprofile=r"C:\Users\runneradmin",
                cargo_home=cargo_home,
                rustup_home=r"C:\Users\runneradmin\.rustup",
                sysroot=sysroot,
                runner_temp=r"D:\a\_temp",
                runner_workspace=r"D:\a\RustLeague",
            )
            dsts = [d for _, d in pairs]
            self.assertEqual(dsts[0], "/home")
            self.assertEqual(dsts[-1], "/src")
            self.assertIn((r"C:\Users\runneradmin", "/home"), pairs)
            self.assertIn(("C:/Users/runneradmin", "/home"), pairs)
            self.assertIn((str(idx_dir), "/crates"), pairs)

            encoded = package_windows.build_encoded_rustflags(pairs)
            parts = encoded.split("\x1f")
            self.assertEqual(parts[:4], ["-C", "target-feature=+crt-static", "-C", "link-arg=/DEBUG:NONE"])
            self.assertIn("--remap-path-prefix", parts)
            self.assertTrue(any(p.endswith("=/src") for p in parts))

    def test_check_words_include_both_slashes(self) -> None:
        words = package_windows.build_check_words([r"D:\a\RustLeague\RustLeague", "ab", "runneradmin"])
        self.assertIn(r"D:\a\RustLeague\RustLeague", words)
        self.assertIn("D:/a/RustLeague/RustLeague", words)
        self.assertIn("runneradmin", words)
        self.assertNotIn("ab", words)

    def test_zip_and_sha256sums(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = pathlib.Path(tmp)
            stage = root / "stage"
            pkg = stage / "RustLeague-0.6.1"
            (pkg / "licenses").mkdir(parents=True)
            (pkg / "RustLeague.exe").write_bytes(b"MZfake")
            (pkg / "LICENSE").write_text("MIT\n", encoding="utf-8")
            (pkg / "THIRD_PARTY_NOTICES.md").write_text("notices\n", encoding="utf-8")
            (pkg / "licenses" / "Rust-dependencies.txt").write_text("deps\n", encoding="utf-8")

            zip_path = root / "dist" / "RustLeague-0.6.1.zip"
            sums_path = root / "dist" / "SHA256SUMS.txt"
            package_windows.create_zip_from_root(stage, zip_path)
            digest = package_windows.write_sha256sums(zip_path, sums_path)

            self.assertEqual(len(digest), 64)
            self.assertEqual(sums_path.read_text(encoding="utf-8"), f"{digest}  RustLeague-0.6.1.zip\n")
            with zipfile.ZipFile(zip_path, "r") as zf:
                names = zf.namelist()
                self.assertEqual(
                    names,
                    [
                        "RustLeague-0.6.1/LICENSE",
                        "RustLeague-0.6.1/RustLeague.exe",
                        "RustLeague-0.6.1/THIRD_PARTY_NOTICES.md",
                        "RustLeague-0.6.1/licenses/Rust-dependencies.txt",
                    ],
                )


if __name__ == "__main__":
    unittest.main()
