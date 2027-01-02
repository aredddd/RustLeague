#!/usr/bin/env python3
"""自动生成 RustLeague GitHub Release Notes。

汇总上一个 v* tag 到当前 tag（或 HEAD）之间关闭的 GitHub Issues 与合并 PR，
解析 Issue 编号与正文中记录的 B 站观众 ID，并保留项目既有启动说明、免责声明模板与 zip SHA-256。
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import pathlib
import re
import subprocess
import sys
import urllib.error
import urllib.parse
import urllib.request
from dataclasses import dataclass, field
from typing import Any


# 行内/单行键值对标签：要求紧跟冒号（: 或 ：），避免误伤“不能给用户点赞”“普通用户权限”等正文句子。
DIRECT_LABEL_RE = re.compile(
    r"""(?ix)
    (?P<open>[（(\[【])?
    (?:\*{1,2}|_{1,2}|`)?
    (?:
        (?:反馈|热心|来自|提出|提交)?\s*(?:B\s*站|bilibili)\s*(?:(?:观众|用户)\s*(?:ID|昵称|名)?|(?:昵称|账号|ID|UP主?|名))?
        | (?:反馈|热心|来自|提出|提交)\s*(?:观众|用户)\s*(?:ID|昵称|名)?
        | 观众\s*(?:ID|昵称|名)?
        | 用户\s*(?:ID|昵称)?
    )
    (?:\*{1,2}|_{1,2}|`)?
    \s*[:：]\s*
    (?P<value>[^\r\n]+)
    """
)

# “来源 / 反馈来源” 仅在值中显式出现 B 站 / bilibili 时提取
SOURCE_LABEL_RE = re.compile(
    r"""(?ix)
    (?P<open>[（(\[【])?
    (?:\*{1,2}|_{1,2}|`)?
    (?:反馈)?来源
    (?:\*{1,2}|_{1,2}|`)?
    \s*[:：]\s*
    (?P<value>[^\r\n]+)
    """
)

# Markdown 表格行：| B站观众 | 小明 |
TABLE_ROW_RE = re.compile(
    r"""(?ix)
    ^\s*\|\s*
    (?:\*{1,2})?
    (?:
        (?:反馈|来自)?\s*(?:B\s*站|bilibili)\s*(?:(?:观众|用户)\s*(?:ID|昵称|名)?|(?:昵称|账号|ID|名))?
        | (?:反馈)?观众\s*(?:ID|昵称|名)?
        | (?:反馈)?用户\s*(?:ID|昵称)?
    )
    (?:\*{1,2})?
    \s*\|\s*
    (?P<value>[^|\r\n]+?)
    \s*\|
    """,
    re.MULTILINE,
)

# GitHub Issue Form 渲染出来的段落标题：
# ### B站观众
#
# 小明
HEADING_RE = re.compile(
    r"""(?ix)
    ^\s*\#{2,6}\s*
    (?:
        (?:反馈|来自)?\s*(?:B\s*站|bilibili)\s*(?:(?:观众|用户)\s*(?:ID|昵称|名)?|(?:昵称|账号|ID|名))?
        | (?:反馈)?观众\s*(?:ID|昵称|名)?
        | (?:反馈)?用户\s*(?:ID|昵称)
    )
    (?:\s*[/／(（].*)?
    \s*$
    """
)

CLOSING_ISSUE_RE = re.compile(
    r"(?i)\b(?:close[sd]?|fix(?:e[sd])?|resolve[sd]?)\s+#(\d+)\b|(?:修复|关闭|解决|关联)\s*#(\d+)"
)
PR_REF_IN_SUBJECT_RE = re.compile(r"(?:Merge pull request #(\d+)\b|\(#(\d+)\)\s*$)")

BRACKET_CLOSE = {"（": "）", "(": ")", "[": "]", "【": "】"}

IGNORED_VALUES = {
    "",
    "-",
    "--",
    "—",
    "无",
    "暂无",
    "没有",
    "未知",
    "待补充",
    "略",
    "none",
    "null",
    "n/a",
    "na",
    "_no response_",
    "no response",
}


@dataclass
class IssueItem:
    number: int
    title: str
    body: str = ""
    closed_at: str | None = None
    state_reason: str | None = None
    viewer_ids: list[str] = field(default_factory=list)


@dataclass
class PullRequestItem:
    number: int
    title: str
    body: str = ""
    merged_at: str | None = None
    merge_commit_sha: str | None = None
    viewer_ids: list[str] = field(default_factory=list)
    linked_issues: list[int] = field(default_factory=list)


def _clean_single_viewer(raw: str) -> str:
    value = raw.strip()
    # 去掉常见成对包裹符（Markdown 加粗/代码/引号）
    for _ in range(3):
        before = value
        value = re.sub(r"^(?:\*\*|__|`|[\"“”'‘’「」『』《》])+", "", value)
        value = re.sub(r"(?:\*\*|__|`|[\"“”'‘’「」『』《》])+$", "", value)
        value = value.strip()
        if value == before:
            break
    # 去掉开头的 @ 和前缀“B站/bilibili”
    value = re.sub(r"^(?:来自\s*)?(?:B\s*站|bilibili)\s*(?:观众|用户|昵称|ID)?\s*[:：]?\s*", "", value, flags=re.I)
    value = value.lstrip("@＠").strip()
    # 去掉尾部标点
    value = value.rstrip(".,。，;；!！?？:：")
    value = value.strip()
    if not value:
        return ""
    if value.lower() in IGNORED_VALUES:
        return ""
    if re.match(r"^https?://", value, flags=re.I):
        return ""
    # 过滤纯数字编号或过长句子（正常昵称一般不超过 40 字符）
    if len(value) > 40:
        return ""
    return value


def _split_viewer_candidates(raw: str, opening_bracket: str | None = None) -> list[str]:
    text = raw.strip()
    if opening_bracket and opening_bracket in BRACKET_CLOSE:
        closing = BRACKET_CLOSE[opening_bracket]
        if closing in text:
            text = text.split(closing, 1)[0]
    else:
        # 截断在同一行的句号/分号或紧随其后的括号备注之前
        text = re.split(r"[;；。]", text, maxsplit=1)[0]
        # 如果行尾有解释性括号如 "小明（原帖链接...）"，保留名字部分
        text = re.sub(r"\s*[（(][^）)]*[）)]\s*$", "", text)

    stripped = text.strip()
    if not stripped or stripped.lower() in IGNORED_VALUES or re.match(r"^https?://", stripped, flags=re.I):
        return []

    parts = re.split(r"\s*(?:[、,，]|&)\s*|\s+/\s+", stripped)
    results: list[str] = []
    for part in parts:
        cleaned = _clean_single_viewer(part)
        if cleaned:
            results.append(cleaned)
    return results


def extract_bilibili_ids(text: str | None) -> list[str]:
    """从 Issue / PR 正文中提取 B 站观众 ID，按出现顺序去重。"""
    if not text:
        return []

    found: list[str] = []
    seen_lower: set[str] = set()

    def add(candidates: list[str]) -> None:
        for item in candidates:
            key = item.lower()
            if key not in seen_lower:
                seen_lower.add(key)
                found.append(item)

    # 1. Markdown 表格行
    for match in TABLE_ROW_RE.finditer(text):
        val = match.group("value").strip()
        if set(val) <= {"-", ":", " "}:
            continue
        add(_split_viewer_candidates(val))

    # 2. 逐行扫描键值与 GitHub Issue Form 段落标题
    lines = text.splitlines()
    in_code_block = False
    for idx, line in enumerate(lines):
        stripped = line.strip()
        if stripped.startswith("```"):
            in_code_block = not in_code_block
            continue
        if in_code_block:
            continue

        # 跳过表格行（已在上面处理）
        if stripped.startswith("|") and stripped.endswith("|"):
            continue

        for match in DIRECT_LABEL_RE.finditer(line):
            add(_split_viewer_candidates(match.group("value"), match.group("open")))

        for match in SOURCE_LABEL_RE.finditer(line):
            raw_val = match.group("value")
            if re.search(r"(?:B\s*站|bilibili)", raw_val, flags=re.I):
                add(_split_viewer_candidates(raw_val, match.group("open")))

        if HEADING_RE.match(line):
            # 取标题后的第一条非空内容行
            for next_line in lines[idx + 1 :]:
                nxt = next_line.strip()
                if not nxt:
                    continue
                if nxt.startswith("#") or nxt.startswith("```"):
                    break
                # 去掉列表前缀
                nxt = re.sub(r"^[-*•>]\s*", "", nxt)
                add(_split_viewer_candidates(nxt))
                break

    return found


def extract_linked_issues(text: str | None) -> list[int]:
    if not text:
        return []
    nums: list[int] = []
    seen: set[int] = set()
    for m in CLOSING_ISSUE_RE.finditer(text):
        n = int(m.group(1) or m.group(2))
        if n not in seen:
            seen.add(n)
            nums.append(n)
    return nums


def parse_iso_utc(value: str) -> dt.datetime:
    normalized = value.strip()
    if normalized.endswith("Z"):
        normalized = normalized[:-1] + "+00:00"
    parsed = dt.datetime.fromisoformat(normalized)
    if parsed.tzinfo is None:
        return parsed.replace(tzinfo=dt.timezone.utc)
    return parsed.astimezone(dt.timezone.utc)


def _git(*args: str, check: bool = True) -> str:
    proc = subprocess.run(["git", *args], capture_output=True, text=True, encoding="utf-8")
    if check and proc.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout.strip()


def find_previous_tag(current_ref: str, current_tag: str) -> str | None:
    # 优先找 current_ref^ 之前最近的可达 v* tag
    parent_tag = _git("describe", "--tags", "--abbrev=0", "--match", "v*", f"{current_ref}^", check=False)
    if parent_tag and parent_tag != current_tag:
        return parent_tag

    # 回退：列出所有按版本排序的 v* tag，找 current_tag 前一个
    tags = [t for t in _git("tag", "--list", "v*", "--sort=-v:refname", check=False).splitlines() if t]
    if current_tag in tags:
        pos = tags.index(current_tag)
        if pos + 1 < len(tags):
            return tags[pos + 1]
        return None
    return tags[0] if tags else None


def has_newer_tag(current_tag: str) -> bool:
    tags = [t for t in _git("tag", "--list", "v*", "--sort=-v:refname", check=False).splitlines() if t]
    if not tags or current_tag not in tags:
        return False
    return tags.index(current_tag) > 0


def tag_timestamp(ref: str) -> str | None:
    ts = _git("for-each-ref", "--format=%(creatordate:iso-strict)", f"refs/tags/{ref}", check=False)
    if ts:
        return ts
    ts = _git("show", "-s", "--format=%cI", ref, check=False)
    return ts or None


def collect_git_commits(prev_tag: str | None, current_ref: str) -> tuple[set[str], list[str], set[int], set[int]]:
    """返回 (commit_shas, non_merge_subjects, pr_numbers_in_commits, issue_numbers_in_commits)。"""
    rev_range = f"{prev_tag}..{current_ref}" if prev_tag else current_ref
    raw_shas = _git("rev-list", rev_range, check=False)
    shas = {line.strip() for line in raw_shas.splitlines() if line.strip()}

    raw_log = _git("log", "--format=%H%x1f%P%x1f%s%x1f%b%x1e", rev_range, check=False)
    subjects: list[str] = []
    pr_nums: set[int] = set()
    issue_nums: set[int] = set()

    for record in raw_log.split("\x1e"):
        record = record.strip()
        if not record:
            continue
        parts = record.split("\x1f")
        if len(parts) < 3:
            continue
        parents = parts[1].split()
        subject = parts[2].strip()
        body = parts[3] if len(parts) > 3 else ""

        for m in PR_REF_IN_SUBJECT_RE.finditer(subject):
            pr_nums.add(int(m.group(1) or m.group(2)))
        for n in extract_linked_issues(f"{subject}\n{body}"):
            issue_nums.add(n)

        if len(parents) <= 1 and subject:
            subjects.append(subject)

    return shas, subjects, pr_nums, issue_nums


def github_api_get_paginated(url: str, token: str | None, max_pages: int = 10) -> list[dict[str, Any]]:
    items: list[dict[str, Any]] = []
    next_url: str | None = url
    pages = 0

    while next_url and pages < max_pages:
        pages += 1
        headers = {
            "Accept": "application/vnd.github+json",
            "User-Agent": "RustLeague-Release-Notes",
            "X-GitHub-Api-Version": "2022-11-28",
        }
        if token:
            headers["Authorization"] = f"Bearer {token}"

        req = urllib.request.Request(next_url, headers=headers)
        with urllib.request.urlopen(req, timeout=30) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            if isinstance(data, list):
                items.extend(data)
            else:
                items.append(data)

            link_header = resp.headers.get("Link", "")
            next_match = re.search(r'<([^>]+)>;\s*rel="next"', link_header)
            next_url = next_match.group(1) if next_match else None

    return items


def github_api_get_one(url: str, token: str | None) -> dict[str, Any] | None:
    headers = {
        "Accept": "application/vnd.github+json",
        "User-Agent": "RustLeague-Release-Notes",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    if token:
        headers["Authorization"] = f"Bearer {token}"

    req = urllib.request.Request(url, headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=30) as resp:
            data = json.loads(resp.read().decode("utf-8"))
            return data if isinstance(data, dict) else None
    except urllib.error.HTTPError as exc:
        if exc.code == 404:
            return None
        raise


def filter_and_build_items(
    raw_issues: list[dict[str, Any]],
    raw_pulls: list[dict[str, Any]],
    *,
    since_dt: dt.datetime | None,
    until_dt: dt.datetime | None,
    commit_shas: set[str],
    pr_numbers_in_commits: set[int],
    issue_numbers_in_commits: set[int],
    extra_issues_fetcher: Any = None,
) -> tuple[list[IssueItem], list[PullRequestItem]]:
    pulls_by_num: dict[int, PullRequestItem] = {}
    referenced_issues: set[int] = set(issue_numbers_in_commits)

    for pr in raw_pulls:
        merged_at = pr.get("merged_at")
        if not merged_at:
            continue
        number = int(pr["number"])
        merge_sha = pr.get("merge_commit_sha")
        merged_dt = parse_iso_utc(merged_at)

        in_window = (since_dt is None or merged_dt > since_dt) and (until_dt is None or merged_dt <= until_dt)
        in_commits = (merge_sha in commit_shas) or (number in pr_numbers_in_commits)

        if not (in_window or in_commits):
            continue

        body = pr.get("body") or ""
        linked = extract_linked_issues(body)
        referenced_issues.update(linked)
        pulls_by_num[number] = PullRequestItem(
            number=number,
            title=(pr.get("title") or "").strip(),
            body=body,
            merged_at=merged_at,
            merge_commit_sha=merge_sha,
            viewer_ids=extract_bilibili_ids(body),
            linked_issues=linked,
        )

    issues_by_num: dict[int, IssueItem] = {}
    for issue in raw_issues:
        if "pull_request" in issue:
            continue
        number = int(issue["number"])
        closed_at = issue.get("closed_at")
        state_reason = issue.get("state_reason")
        in_window = False
        if closed_at:
            closed_dt = parse_iso_utc(closed_at)
            in_window = (since_dt is None or closed_dt > since_dt) and (until_dt is None or closed_dt <= until_dt)

        explicitly_linked = number in referenced_issues
        if state_reason == "not_planned" and not explicitly_linked:
            continue
        if not (in_window or explicitly_linked):
            continue

        body = issue.get("body") or ""
        issues_by_num[number] = IssueItem(
            number=number,
            title=(issue.get("title") or "").strip(),
            body=body,
            closed_at=closed_at,
            state_reason=state_reason,
            viewer_ids=extract_bilibili_ids(body),
        )

    # 补充查询被提交/PR 显式引用但未出现在时间窗分页里的 Issue
    if extra_issues_fetcher is not None:
        for num in sorted(referenced_issues):
            if num in issues_by_num:
                continue
            extra = extra_issues_fetcher(num)
            if not extra or "pull_request" in extra:
                continue
            body = extra.get("body") or ""
            issues_by_num[num] = IssueItem(
                number=num,
                title=(extra.get("title") or "").strip(),
                body=body,
                closed_at=extra.get("closed_at"),
                state_reason=extra.get("state_reason"),
                viewer_ids=extract_bilibili_ids(body),
            )

    issues = [issues_by_num[k] for k in sorted(issues_by_num)]
    pulls = [pulls_by_num[k] for k in sorted(pulls_by_num)]
    return issues, pulls


def render_release_notes(
    *,
    version: str,
    zip_sha256: str,
    issues: list[IssueItem],
    pulls: list[PullRequestItem],
    commits: list[str] | None = None,
    prev_tag: str | None = None,
    current_tag: str | None = None,
    repo: str | None = None,
) -> str:
    """按 RustLeague 既有 Release 风格渲染完整的 Release Notes Markdown。"""
    clean_version = version.lstrip("v")
    lines: list[str] = [
        "Rust 原生的英雄联盟客户端界面，用来替代官方客户端界面。",
        "",
        f"**下载**：RustLeague-{clean_version}.zip，解压后双击 RustLeague.exe。",
        "",
        "**启动方式**",
        "- RustLeague 本身不依赖 WeGame，也不修改任何客户端文件，只要官方后台登录运行即可接管。",
        r"- **国服**：可直接运行游戏目录下的 `TCLS\Client.exe` 启动并登录（也可继续使用 WeGame）。",
        "- **外服**：直接通过 Riot Client 启动并登录即可。未检测到客户端时，等待页会自动探测并提供一键启动入口。",
        "",
        f"**{clean_version}**",
    ]

    all_viewers: list[str] = []
    seen_viewers: set[str] = set()

    def record_viewers(ids: list[str]) -> None:
        for vid in ids:
            key = vid.lower()
            if key not in seen_viewers:
                seen_viewers.add(key)
                all_viewers.append(vid)

    if issues:
        lines.append("")
        lines.append("**已修复与完成（Issues）**")
        for item in issues:
            record_viewers(item.viewer_ids)
            if item.viewer_ids:
                credit = "、".join(item.viewer_ids)
                lines.append(f"- #{item.number} {item.title}（感谢 B 站观众：{credit}）")
            else:
                lines.append(f"- #{item.number} {item.title}")

    if pulls:
        lines.append("")
        lines.append("**合并的变更（PRs）**")
        for pr in pulls:
            record_viewers(pr.viewer_ids)
            if pr.viewer_ids:
                credit = "、".join(pr.viewer_ids)
                lines.append(f"- #{pr.number} {pr.title}（感谢 B 站观众：{credit}）")
            else:
                lines.append(f"- #{pr.number} {pr.title}")

    if not issues and not pulls:
        fallback = [c for c in (commits or []) if c.strip()]
        if fallback:
            for subject in fallback:
                lines.append(f"- {subject}")
        else:
            lines.append("- 常规维护与构建更新。")

    if all_viewers:
        lines.append("")
        lines.append("**观众致谢**")
        lines.append(f"- 感谢 B 站观众的反馈与支持：{'、'.join(all_viewers)}")

    if repo and prev_tag and current_tag:
        lines.append("")
        lines.append(f"**完整变更对比**：https://github.com/{repo}/compare/{prev_tag}...{current_tag}")

    lines.extend(
        [
            "",
            "**使用前请知道**",
            "- 这是非官方项目，与 Riot Games、腾讯、Rust Foundation 无关，相关商标归各自所有者。",
            "- 只使用本机客户端接口，不读写游戏本体进程，不修改客户端文件。即便如此，仍不能排除账号被处罚的风险，请自行决定是否使用。",
            "- “自动接受对局”和“自动再来一局”属于可选便利开关，按需开启、风险自担。",
            "- 程序没有代码签名，Windows 首次打开可能弹出安全提示。",
            "",
            f"SHA-256（zip）：{zip_sha256}",
            "",
        ]
    )
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description="Generate RustLeague GitHub Release Notes")
    parser.add_argument("--repo", required=True, help="GitHub repository in owner/name format")
    parser.add_argument("--tag", required=True, help="Current release tag, e.g. v0.6.1")
    parser.add_argument("--ref", default="HEAD", help="Git ref corresponding to current release (default: HEAD)")
    parser.add_argument("--prev-tag", default="", help="Optional previous tag override")
    parser.add_argument("--sha256", required=True, help="SHA-256 hex digest of RustLeague-<version>.zip")
    parser.add_argument("--output", required=True, help="Path to write rendered Markdown")
    parser.add_argument("--offline", action="store_true", help="Skip GitHub API calls and only use git commits")
    args = parser.parse_args(argv)

    prev_tag = args.prev_tag or find_previous_tag(args.ref, args.tag)
    since_iso = tag_timestamp(prev_tag) if prev_tag else None
    since_dt = parse_iso_utc(since_iso) if since_iso else None

    if has_newer_tag(args.tag):
        until_iso = tag_timestamp(args.tag) or tag_timestamp(args.ref)
        until_dt = parse_iso_utc(until_iso) if until_iso else dt.datetime.now(dt.timezone.utc)
    else:
        until_dt = dt.datetime.now(dt.timezone.utc)

    commit_shas, subjects, pr_nums, issue_nums = collect_git_commits(prev_tag, args.ref)

    raw_issues: list[dict[str, Any]] = []
    raw_pulls: list[dict[str, Any]] = []
    token = os.environ.get("GITHUB_TOKEN") or os.environ.get("GH_TOKEN")

    if not args.offline:
        base = f"https://api.github.com/repos/{args.repo}"
        issue_params = {"state": "closed", "sort": "updated", "direction": "desc", "per_page": "100"}
        if since_iso:
            issue_params["since"] = since_iso
        issues_url = f"{base}/issues?{urllib.parse.urlencode(issue_params)}"
        pulls_url = f"{base}/pulls?state=closed&sort=updated&direction=desc&per_page=100"

        raw_issues = github_api_get_paginated(issues_url, token)
        raw_pulls = github_api_get_paginated(pulls_url, token)

        def fetch_extra(num: int) -> dict[str, Any] | None:
            return github_api_get_one(f"{base}/issues/{num}", token)

    else:
        fetch_extra = None

    issues, pulls = filter_and_build_items(
        raw_issues,
        raw_pulls,
        since_dt=since_dt,
        until_dt=until_dt,
        commit_shas=commit_shas,
        pr_numbers_in_commits=pr_nums,
        issue_numbers_in_commits=issue_nums,
        extra_issues_fetcher=fetch_extra,
    )

    notes = render_release_notes(
        version=args.tag,
        zip_sha256=args.sha256,
        issues=issues,
        pulls=pulls,
        commits=subjects,
        prev_tag=prev_tag,
        current_tag=args.tag,
        repo=args.repo,
    )

    out_path = pathlib.Path(args.output)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(notes, encoding="utf-8")
    print(
        f"Generated release notes for {args.tag} (prev={prev_tag or 'none'}): "
        f"{len(issues)} issues, {len(pulls)} PRs -> {out_path}"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
