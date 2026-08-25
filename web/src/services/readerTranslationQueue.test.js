import { describe, expect, it, vi } from "vitest";
import {
  createReaderTranslationQueue,
  translationSourceFingerprint,
} from "./readerTranslationQueue.js";

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, reject, resolve };
}

async function flushPromises() {
  await Promise.resolve();
  await Promise.resolve();
}

describe("reader translation queue", () => {
  it("fingerprints the complete source without exposing it in the key", () => {
    const first = translationSourceFingerprint([
      { id: "message-subject", format: "plain", content: "private subject" },
      { id: "body", format: "plain", content: "private message" },
    ]);
    const same = translationSourceFingerprint([
      { id: "message-subject", format: "plain", content: "private subject" },
      { id: "body", format: "plain", content: "private message" },
    ]);
    const changed = translationSourceFingerprint([
      { id: "message-subject", format: "plain", content: "changed subject" },
      { id: "body", format: "plain", content: "private message" },
    ]);
    const changedBody = translationSourceFingerprint([
      { id: "message-subject", format: "plain", content: "private subject" },
      { id: "body", format: "plain", content: "changed message" },
    ]);

    expect(first).toBe(same);
    expect(first).not.toBe(changed);
    expect(first).not.toBe(changedBody);
    expect(first).not.toContain("private subject");
    expect(first).not.toContain("private message");
  });

  it("runs at most two messages concurrently and keeps completed results", async () => {
    const queue = createReaderTranslationQueue({ maxConcurrent: 2 });
    const jobs = [deferred(), deferred(), deferred()];
    const runs = jobs.map((job) => vi.fn(() => job.promise));

    for (let index = 0; index < jobs.length; index += 1) {
      queue.enqueue({
        key: `message:${index}`,
        sourceFingerprint: `source:${index}`,
        language: "ja",
        run: runs[index],
      });
    }
    await flushPromises();

    expect(runs[0]).toHaveBeenCalledOnce();
    expect(runs[1]).toHaveBeenCalledOnce();
    expect(runs[2]).not.toHaveBeenCalled();
    expect(queue.getSnapshot("message:2", "source:2").status).toBe("queued");

    jobs[0].resolve({ parts: [{ id: "body", content: "一" }] });
    await flushPromises();
    await flushPromises();

    expect(runs[2]).toHaveBeenCalledOnce();
    expect(queue.getSnapshot("message:0", "source:0")).toMatchObject({
      status: "completed",
      language: "ja",
      showTranslated: true,
      translatedParts: [{ id: "body", content: "一" }],
    });
    expect(queue.getSnapshot("message:0", "different-source")).toBeNull();

    jobs[1].resolve({ parts: [{ id: "body", content: "二" }] });
    jobs[2].resolve({ parts: [{ id: "body", content: "三" }] });
    await flushPromises();
  });

  it("retains the previous translation while replacing its language", async () => {
    const queue = createReaderTranslationQueue();
    const first = deferred();
    queue.enqueue({
      key: "message:1",
      sourceFingerprint: "source:1",
      language: "ja",
      run: () => first.promise,
    });
    first.resolve({ parts: [{ id: "body", content: "日本語" }] });
    await flushPromises();
    await flushPromises();

    const second = deferred();
    queue.enqueue({
      key: "message:1",
      sourceFingerprint: "source:1",
      language: "fr",
      run: () => second.promise,
    });
    await flushPromises();

    expect(queue.getSnapshot("message:1", "source:1")).toMatchObject({
      status: "loading",
      language: "ja",
      requestedLanguage: "fr",
      translatedParts: [{ id: "body", content: "日本語" }],
    });

    const failure = new Error("provider detail");
    failure.userMessage = "法语翻译失败，请重试。";
    second.reject(failure);
    await flushPromises();
    await flushPromises();

    expect(queue.getSnapshot("message:1", "source:1")).toMatchObject({
      status: "completed",
      language: "ja",
      translatedParts: [{ id: "body", content: "日本語" }],
      error: "法语翻译失败，请重试。",
    });
  });

  it("deduplicates an identical in-flight translation", async () => {
    const queue = createReaderTranslationQueue();
    const job = deferred();
    const run = vi.fn(() => job.promise);
    const request = {
      key: "message:1",
      sourceFingerprint: "source:1",
      language: "en",
      run,
    };

    expect(queue.enqueue(request)).toBe(true);
    expect(queue.enqueue(request)).toBe(false);
    await flushPromises();
    expect(run).toHaveBeenCalledOnce();

    job.resolve({ parts: [{ id: "body", content: "English" }] });
    await flushPromises();
  });

  it("restores a persisted translation as completed without running the task", () => {
    const queue = createReaderTranslationQueue();
    const run = vi.fn(() => Promise.resolve({ parts: [] }));

    const restored = queue.restoreCompleted("message:9", "source:9", {
      language: "zh-Hans",
      translatedParts: [{ id: "message-subject", content: "你好" }],
      translatedCount: 1,
      totalCount: 1,
      showTranslated: true,
    });

    expect(restored).toBe(true);
    expect(run).not.toHaveBeenCalled();
    expect(queue.getSnapshot("message:9", "source:9")).toMatchObject({
      status: "completed",
      language: "zh-Hans",
      showTranslated: true,
      translatedParts: [{ id: "message-subject", content: "你好" }],
    });

    // Enqueueing the same source with the same language must hit the restored
    // cache instead of starting a new AI request.
    expect(
      queue.enqueue({
        key: "message:9",
        sourceFingerprint: "source:9",
        language: "zh-Hans",
        run,
      }),
    ).toBe(false);
    expect(run).not.toHaveBeenCalled();

    // A different fingerprint must not be served from the restored entry.
    expect(queue.getSnapshot("message:9", "source:different")).toBeNull();
  });

  it("ignores restoring when the fingerprint is missing or mismatched", () => {
    const queue = createReaderTranslationQueue();
    expect(queue.restoreCompleted("", "source:1", { language: "ja" })).toBe(false);
    expect(
      queue.restoreCompleted("message:2", "", { language: "ja", translatedParts: [] }),
    ).toBe(false);
    expect(queue.getSnapshot("message:2", "source:2")).toBeNull();

    queue.restoreCompleted("message:2", "source:2", {
      language: "ja",
      translatedParts: [{ id: "body", content: "一" }],
    });
    queue.restoreCompleted("message:2", "source:3", {
      language: "fr",
      translatedParts: [{ id: "body", content: "un" }],
    });
    expect(queue.getSnapshot("message:2", "source:2")).toMatchObject({
      language: "ja",
      translatedParts: [{ id: "body", content: "一" }],
    });
    expect(queue.getSnapshot("message:2", "source:3")).toBeNull();
  });

  it("never restores over a queued translation task", () => {
    const queue = createReaderTranslationQueue({ maxConcurrent: 1 });
    const first = deferred();
    const second = deferred();
    queue.enqueue({
      key: "message:1",
      sourceFingerprint: "source:1",
      language: "ja",
      run: vi.fn(() => first.promise),
    });
    queue.enqueue({
      key: "message:9",
      sourceFingerprint: "source:9",
      language: "ja",
      run: vi.fn(() => second.promise),
    });
    expect(queue.getSnapshot("message:9", "source:9")?.status).toBe("queued");

    const restored = queue.restoreCompleted("message:9", "source:9", {
      language: "zh-Hans",
      translatedParts: [{ id: "body", content: "旧缓存" }],
      translatedAtMs: Date.now(),
      showTranslated: true,
    });

    expect(restored).toBe(false);
    expect(queue.getSnapshot("message:9", "source:9")).toMatchObject({
      status: "queued",
      requestedLanguage: "ja",
    });
    expect(queue.getSnapshot("message:9", "source:9").translatedParts).toBeNull();
  });

  it("never restores over a loading translation task", async () => {
    const queue = createReaderTranslationQueue();
    queue.enqueue({
      key: "message:9",
      sourceFingerprint: "source:9",
      language: "ja",
      run: vi.fn(() => deferred().promise),
    });
    await flushPromises();
    expect(queue.getSnapshot("message:9", "source:9")?.status).toBe("loading");

    const restored = queue.restoreCompleted("message:9", "source:9", {
      language: "zh-Hans",
      translatedParts: [{ id: "body", content: "旧缓存" }],
      translatedAtMs: Date.now(),
      showTranslated: true,
    });

    expect(restored).toBe(false);
    expect(queue.getSnapshot("message:9", "source:9")).toMatchObject({
      status: "loading",
      requestedLanguage: "ja",
    });
  });

  it("does not replace a newer runtime completion with an older persisted one", async () => {
    const queue = createReaderTranslationQueue();
    const job = deferred();
    queue.enqueue({
      key: "message:9",
      sourceFingerprint: "source:9",
      language: "ja",
      run: vi.fn(() => job.promise),
    });
    await flushPromises();
    job.resolve({ parts: [{ id: "body", content: "运行时新结果" }] });
    await flushPromises();
    expect(queue.getSnapshot("message:9", "source:9")?.status).toBe("completed");

    const restored = queue.restoreCompleted("message:9", "source:9", {
      language: "zh-Hans",
      translatedParts: [{ id: "body", content: "旧缓存" }],
      translatedAtMs: Date.now() - 60_000,
      showTranslated: true,
    });

    expect(restored).toBe(false);
    expect(queue.getSnapshot("message:9", "source:9")).toMatchObject({
      language: "ja",
      translatedParts: [{ id: "body", content: "运行时新结果" }],
    });
  });

  it("restores a persisted result only when it is strictly newer than the runtime one", async () => {
    const queue = createReaderTranslationQueue();
    const job = deferred();
    queue.enqueue({
      key: "message:9",
      sourceFingerprint: "source:9",
      language: "ja",
      run: vi.fn(() => job.promise),
    });
    await flushPromises();
    job.resolve({ parts: [{ id: "body", content: "运行时结果" }] });
    await flushPromises();
    const runtimeCompletedAt = queue.getSnapshot("message:9", "source:9")
      .completedAtMs;
    expect(runtimeCompletedAt).toBeGreaterThan(0);

    const stale = queue.restoreCompleted("message:9", "source:9", {
      language: "zh-Hans",
      translatedParts: [{ id: "body", content: "旧于运行时" }],
      translatedAtMs: runtimeCompletedAt - 5,
      showTranslated: true,
    });
    expect(stale).toBe(false);
    expect(queue.getSnapshot("message:9", "source:9")).toMatchObject({
      language: "ja",
      translatedParts: [{ id: "body", content: "运行时结果" }],
    });

    const newer = queue.restoreCompleted("message:9", "source:9", {
      language: "zh-Hans",
      translatedParts: [{ id: "body", content: "更新的持久化译文" }],
      translatedAtMs: runtimeCompletedAt + 5,
      showTranslated: true,
    });
    expect(newer).toBe(true);
    expect(queue.getSnapshot("message:9", "source:9")).toMatchObject({
      status: "completed",
      language: "zh-Hans",
      translatedParts: [{ id: "body", content: "更新的持久化译文" }],
      showTranslated: true,
    });
    expect(queue.getSnapshot("message:9", "source:9").completedAtMs).toBe(
      runtimeCompletedAt + 5,
    );
  });

  it("restores with a completion timestamp on a fresh key", () => {
    const queue = createReaderTranslationQueue();
    expect(
      queue.restoreCompleted("message:9", "source:9", {
        language: "zh-Hans",
        translatedParts: [{ id: "body", content: "缓存" }],
        translatedAtMs: 1_234,
        showTranslated: true,
      }),
    ).toBe(true);
    expect(queue.getSnapshot("message:9", "source:9").completedAtMs).toBe(1_234);
  });
});
