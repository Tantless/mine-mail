const retainedBodyFields = [
  "body_text",
  "body_html",
  "body_render_mode",
  "body_segments",
  "body_html_available",
  "body_html_loaded",
  "has_remote_images",
  "attachments",
  "attachment_names",
  "body_fetched",
];

const summaryBodyPayloadFields = [
  "body_text",
  "body_html",
  "body_render_mode",
  "body_segments",
  "body_html_loaded",
  "has_remote_images",
  "attachments",
];

export const frontendBodyCacheLimits = Object.freeze({
  maxEntries: 24,
  maxBytes: 32 * 1024 * 1024,
});

export function bodySnapshot(message) {
  return Object.fromEntries(
    retainedBodyFields.map((field) => [field, message?.[field]]),
  );
}

export function mailboxSummarySnapshot(message) {
  if (!message || typeof message !== "object") return message;
  const summary = { ...message };
  for (const field of summaryBodyPayloadFields) delete summary[field];
  return summary;
}

function approximateBytes(value, seen = new Set()) {
  if (value === null || value === undefined) return 0;
  if (typeof value === "string") return value.length * 2;
  if (typeof value === "number" || typeof value === "bigint") return 8;
  if (typeof value === "boolean") return 4;
  if (typeof value !== "object" || seen.has(value)) return 0;
  seen.add(value);
  if (Array.isArray(value)) {
    return value.reduce(
      (total, item) => total + approximateBytes(item, seen),
      0,
    );
  }
  return Object.entries(value).reduce(
    (total, [key, item]) =>
      total + key.length * 2 + approximateBytes(item, seen),
    0,
  );
}

export function createBoundedBodyCache({
  maxEntries = frontendBodyCacheLimits.maxEntries,
  maxBytes = frontendBodyCacheLimits.maxBytes,
} = {}) {
  if (!Number.isInteger(maxEntries) || maxEntries <= 0) {
    throw new TypeError("maxEntries must be a positive integer");
  }
  if (!Number.isFinite(maxBytes) || maxBytes <= 0) {
    throw new TypeError("maxBytes must be positive");
  }

  const entries = new Map();
  let retainedBytes = 0;

  const remove = (key) => {
    const existing = entries.get(key);
    if (!existing) return false;
    entries.delete(key);
    retainedBytes -= existing.bytes;
    return true;
  };

  const prune = () => {
    while (entries.size > maxEntries || retainedBytes > maxBytes) {
      const oldestKey = entries.keys().next().value;
      if (oldestKey === undefined) break;
      remove(oldestKey);
    }
  };

  return {
    get size() {
      return entries.size;
    },
    get bytes() {
      return retainedBytes;
    },
    clear() {
      entries.clear();
      retainedBytes = 0;
    },
    delete: remove,
    deletePrefix(prefix) {
      for (const key of [...entries.keys()]) {
        if (String(key).startsWith(prefix)) remove(key);
      }
    },
    get(key) {
      const existing = entries.get(key);
      if (!existing) return undefined;
      entries.delete(key);
      entries.set(key, existing);
      return existing.value;
    },
    set(key, value) {
      if (key === null || key === undefined) return false;
      const bytes = approximateBytes(value);
      remove(key);
      if (bytes > maxBytes) return false;
      entries.set(key, { value, bytes });
      retainedBytes += bytes;
      prune();
      return entries.has(key);
    },
  };
}
