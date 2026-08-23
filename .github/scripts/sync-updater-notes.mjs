import fs from "node:fs";
import { fileURLToPath } from "node:url";
import { resolve } from "node:path";

export const updaterNotesLimit = 1600;

export function extractUpdaterNotes(releaseMarkdown) {
  const lines = String(releaseMarkdown ?? "")
    .replace(/\r\n?/g, "\n")
    .split("\n");
  const headingIndexes = lines.flatMap((line, index) =>
    /^##[ \t]+本次更新[ \t]*$/.test(line) ? [index] : [],
  );

  if (headingIndexes.length !== 1) {
    throw new Error(
      `Release notes must contain exactly one "## 本次更新" section; found ${headingIndexes.length}.`,
    );
  }

  const start = headingIndexes[0];
  const followingHeading = lines.findIndex(
    (line, index) => index > start && /^##(?:[ \t]+|$)/.test(line),
  );
  const end = followingHeading === -1 ? lines.length : followingHeading;
  const sectionLines = lines.slice(start, end);
  const content = sectionLines.slice(1).join("\n").trim();
  if (!content) {
    throw new Error('Release notes section "## 本次更新" must not be empty.');
  }

  const notes = sectionLines.join("\n").trim();
  if (notes.length > updaterNotesLimit) {
    throw new Error(
      `Updater notes contain ${notes.length} characters; the limit is ${updaterNotesLimit}.`,
    );
  }
  return notes;
}

export function syncUpdaterNotes({ manifest, releaseMarkdown }) {
  if (!manifest || typeof manifest !== "object" || Array.isArray(manifest)) {
    throw new Error("latest.json is not a JSON object.");
  }
  return {
    ...manifest,
    notes: extractUpdaterNotes(releaseMarkdown),
  };
}

const isMain =
  process.argv[1] && fileURLToPath(import.meta.url) === resolve(process.argv[1]);
if (isMain) {
  const [manifestPath, releaseNotesPath] = process.argv.slice(2);
  if (!manifestPath || !releaseNotesPath) {
    throw new Error(
      "Usage: node sync-updater-notes.mjs <latest.json> <release-notes.md>",
    );
  }
  const manifest = JSON.parse(fs.readFileSync(manifestPath, "utf8"));
  const releaseMarkdown = fs.readFileSync(releaseNotesPath, "utf8");
  const synchronized = syncUpdaterNotes({ manifest, releaseMarkdown });
  fs.writeFileSync(
    manifestPath,
    `${JSON.stringify(synchronized, null, 2)}\n`,
  );
  console.log('Synchronized latest.json notes from "## 本次更新".');
}
