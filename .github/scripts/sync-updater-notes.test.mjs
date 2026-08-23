import assert from "node:assert/strict";
import test from "node:test";

import {
  extractUpdaterNotes,
  syncUpdaterNotes,
  updaterNotesLimit,
} from "./sync-updater-notes.mjs";

const completeReleaseNotes = `## 本次更新

- 新增现代化提示音。
- 修复更新说明来源。

## 下载与系统要求

- Windows installer

## 应用内更新

在设置中检查更新。
`;

test("extracts only the curated update section", () => {
  assert.equal(
    extractUpdaterNotes(completeReleaseNotes),
    "## 本次更新\n\n- 新增现代化提示音。\n- 修复更新说明来源。",
  );
});

test("normalizes CRLF release notes", () => {
  assert.equal(
    extractUpdaterNotes(completeReleaseNotes.replaceAll("\n", "\r\n")),
    "## 本次更新\n\n- 新增现代化提示音。\n- 修复更新说明来源。",
  );
});

test("updates only the manifest notes field", () => {
  const manifest = {
    version: "1.4.4",
    pub_date: "2026-08-23T00:00:00Z",
    notes: "## 下载与系统要求",
    platforms: {
      "windows-x86_64": { url: "https://example.invalid", signature: "sig" },
    },
  };

  const synchronized = syncUpdaterNotes({
    manifest,
    releaseMarkdown: completeReleaseNotes,
  });

  assert.equal(
    synchronized.notes,
    "## 本次更新\n\n- 新增现代化提示音。\n- 修复更新说明来源。",
  );
  assert.deepEqual(
    { ...synchronized, notes: manifest.notes },
    manifest,
  );
  assert.equal(manifest.notes, "## 下载与系统要求");
});

for (const [name, releaseMarkdown, pattern] of [
  ["missing section", "## 下载与系统要求\n\n- Windows", /found 0/],
  [
    "duplicate section",
    "## 本次更新\n\n- one\n\n## 本次更新\n\n- two",
    /found 2/,
  ],
  ["empty section", "## 本次更新\n\n## 下载与系统要求", /must not be empty/],
]) {
  test(`rejects ${name}`, () => {
    assert.throws(() => extractUpdaterNotes(releaseMarkdown), pattern);
  });
}

test("rejects notes that exceed the application display boundary", () => {
  const oversized = `## 本次更新\n\n- ${"更".repeat(updaterNotesLimit)}`;
  assert.throws(() => extractUpdaterNotes(oversized), /the limit is 1600/);
});
