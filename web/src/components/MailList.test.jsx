import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { MailList } from "./MailList.jsx";

const firstMessage = {
  id: "mail-inbox-11",
  uid: 11,
  mailbox: "INBOX",
  sender: { name: "林然", email: "lin@example.com" },
  subject: "项目进度",
  preview: "这是已同步的摘要",
  sent_at: "2026-07-28T08:00:00.000Z",
  flags: [],
};

const secondMessage = {
  id: "mail-inbox-10",
  uid: 10,
  mailbox: "INBOX",
  sender: { name: "陈冬", email: "chen@example.com" },
  subject: "会议安排",
  preview: "明天下午见",
  sent_at: "2026-07-27T08:00:00.000Z",
  flags: ["\\Seen", "\\Flagged"],
};

function renderMailList(overrides = {}) {
  const baseProps = {
    folderRole: "inbox",
    messages: [],
    selectedMessageId: null,
    onSelect: vi.fn(),
    onToggleStar: vi.fn(),
    query: "",
    onQueryChange: vi.fn(),
    filter: "all",
    onFilterChange: vi.fn(),
    onSync: vi.fn(),
    syncState: "idle",
    canSync: true,
  };
  const view = render(<MailList {...baseProps} {...overrides} />);
  return {
    ...view,
    rerenderMailList(nextOverrides = {}) {
      view.rerender(
        <MailList
          {...baseProps}
          {...overrides}
          {...nextOverrides}
        />,
      );
    },
  };
}

describe("MailList folder contracts", () => {
  afterEach(cleanup);

  it("keeps bulk checkbox interaction separate from opening a message", async () => {
    const onSelect = vi.fn();
    const toggle = vi.fn();
    renderMailList({ messages: [firstMessage], onSelect,
      batch: { enabled: true, selected: [], count: 0, toggle, toggleAll: vi.fn(), allSelected: false } });
    await userEvent.click(screen.getByRole("checkbox", { name: "选择邮件：项目进度" }));
    expect(toggle).toHaveBeenCalledWith(firstMessage.id);
    expect(onSelect).not.toHaveBeenCalled();
  });

  it("exposes unread state, time, attachments and preview to the row reader", () => {
    const { rerenderMailList } = renderMailList({
      messages: [{ ...firstMessage, attachment_names: ["进度.pdf"] }],
    });
    expect(screen.getByRole("button", {
      name: "打开邮件：林然，项目进度",
      description: /未读。时间：.*附件：进度.pdf。这是已同步的摘要/,
    })).toBeTruthy();
    rerenderMailList({ messages: [{ ...firstMessage, flags: ["\\Seen", "\\Flagged"] }] });
    expect(screen.getByRole("button", {
      name: "打开邮件：林然，项目进度", description: /已读。已收藏。/,
    })).toBeTruthy();
  });

  it.each([
    ["inbox", "收件箱", "INBOX", "同步收件箱", ["全部", "未读", "收藏"]],
    ["starred", "已收藏", "STARRED", "同步已收藏邮件", []],
    ["sent", "已发送", "SENT", "同步已发送", ["全部", "收藏"]],
    ["drafts", "草稿", "DRAFTS", "同步草稿", []],
    ["outbox", "发件队列", "OUTBOX", "刷新发件队列", []],
    ["archive", "归档", "ARCHIVE", "同步归档", ["全部", "未读", "收藏"]],
    ["trash", "垃圾箱", "TRASH", "同步垃圾箱", ["全部", "未读"]],
  ])(
    "uses %s-specific heading, filters, and sync copy",
    (folderRole, title, eyebrow, syncLabel, filters) => {
      const { container } = renderMailList({ folderRole });

      expect(screen.getByRole("heading", { name: title })).toBeTruthy();
      expect(screen.getByText(eyebrow)).toBeTruthy();
      expect(screen.getByRole("button", { name: syncLabel })).toBeTruthy();
      expect(
        Array.from(container.querySelectorAll(".mail-tab")).map(
          (tab) => tab.textContent,
        ),
      ).toEqual(filters);
      expect(container.querySelector(".empty-list")).toBeNull();
    },
  );

  it("infers the folder role from the legacy folderLabel prop", () => {
    const { container } = renderMailList({
      folderRole: undefined,
      folderLabel: "草稿",
    });

    expect(screen.getByText("DRAFTS")).toBeTruthy();
    expect(container.querySelector(".mail-tab")).toBeNull();
  });

  it.each(["starred", "drafts", "outbox"])(
    "uses a compact count row when %s has no tabs",
    (folderRole) => {
      const { container } = renderMailList({ folderRole });

      expect(
        container.querySelector(".mail-tabs")?.getAttribute("data-compact"),
      ).toBe("true");
      expect(
        container.querySelector(".list-heading__meta .mail-tabs__count"),
      ).toBeTruthy();
      expect(
        container.querySelector(".mail-tabs > .mail-tabs__count"),
      ).toBeNull();
    },
  );

  it("keeps the full-height status row when folder tabs are present", () => {
    const { container } = renderMailList({ folderRole: "inbox" });

    expect(
      container.querySelector(".mail-tabs")?.getAttribute("data-compact"),
    ).toBeNull();
    expect(
      container.querySelector(".mail-tabs > .mail-tabs__count"),
    ).toBeTruthy();
    expect(
      container.querySelector(".list-heading__meta .mail-tabs__count"),
    ).toBeNull();
  });

  it.each(["drafts", "outbox", "trash"])(
    "does not expose meaningless star controls in %s",
    (folderRole) => {
      renderMailList({
        folderRole,
        messages: [{ ...firstMessage, kind: folderRole.slice(0, -1) }],
      });

      expect(screen.queryByRole("button", { name: /收藏：/ })).toBeNull();
    },
  );

  it.each([
    ["inbox", "正在同步收件箱"],
    ["starred", "正在同步已收藏邮件"],
    ["sent", "正在同步已发送"],
    ["drafts", "正在同步草稿"],
    ["outbox", "正在刷新发件队列"],
    ["archive", "正在同步归档"],
    ["trash", "正在同步垃圾箱"],
  ])("names active %s synchronization precisely", (folderRole, label) => {
    renderMailList({ folderRole, syncState: "syncing" });

    const sync = screen.getByRole("button", { name: label });
    expect(sync.disabled).toBe(true);
    expect(sync.getAttribute("aria-busy")).toBe("true");
  });

  it("does not restart the explicit Starred sync affordance for a trailing mailbox refresh", () => {
    renderMailList({
      folderRole: "starred",
      syncState: "done",
      loadState: { phase: "syncing", completed: 1, total: 1 },
    });

    const sync = screen.getByRole("button", { name: "同步已收藏邮件" });
    expect(sync.disabled).toBe(false);
    expect(sync.getAttribute("aria-busy")).toBeNull();
    expect(sync.classList.contains("is-spinning")).toBe(false);
  });

  it("centers loading feedback while an empty mailbox loads", () => {
    const { container, rerenderMailList } = renderMailList({
      loadState: { phase: "syncing", completed: 0, total: null },
    });

    const loading = screen.getByText("加载中…").closest(
      ".mail-list-center-state",
    );
    expect(loading?.dataset.state).toBe("loading");
    expect(loading?.querySelector("svg")?.getAttribute("width")).toBe("18");
    expect(container.querySelector(".mail-sync-feedback")).toBeNull();
    expect(
      container.querySelector(".message-list")?.getAttribute("aria-busy"),
    ).toBe("true");
    expect(
      screen.getByRole("button", { name: "同步收件箱" }).getAttribute(
        "aria-busy",
      ),
    ).toBeNull();

    rerenderMailList({
      loadState: { phase: "syncing", completed: 10, total: 100 },
    });
    expect(screen.getByText("加载中…")).toBeTruthy();
  });

  it("keeps authoritative empty success visible until the folder state changes", () => {
    vi.useFakeTimers();
    try {
      const { container, rerenderMailList } = renderMailList({
        loadState: { phase: "ready", completed: 0, total: null },
        loadMoreState: "complete",
      });

      const success = screen.getByText("加载成功").closest(
        ".mail-list-center-state",
      );
      expect(success?.dataset.state).toBe("success");
      expect(success?.querySelector("svg")?.getAttribute("width")).toBe("18");
      expect(
        container.querySelector(".message-list")?.getAttribute("aria-busy"),
      ).toBeNull();

      act(() => vi.advanceTimersByTime(10_000));
      expect(screen.getByText("加载成功")).toBeTruthy();

      rerenderMailList({
        messages: [firstMessage],
        hasFolderMessages: true,
      });
      expect(screen.queryByText("加载成功")).toBeNull();
      expect(screen.getByText("项目进度")).toBeTruthy();
    } finally {
      vi.useRealTimers();
    }
  });

  it("centers a retryable failure when an empty mailbox cannot load", () => {
    const { container } = renderMailList({
      loadState: { phase: "error", completed: 0, total: null },
    });

    const failure = screen
      .getByText("加载失败，请点击右上角重试")
      .closest(".mail-list-center-state");
    expect(failure?.dataset.state).toBe("error");
    expect(failure?.getAttribute("role")).toBe("alert");
    expect(failure?.querySelector("svg")?.getAttribute("width")).toBe("18");
    expect(container.querySelector(".mail-sync-feedback")).toBeNull();
  });

  it("keeps background synchronization quiet when cached rows are visible", () => {
    renderMailList({
      messages: [firstMessage],
      loadState: { phase: "syncing", completed: 1, total: 100 },
    });

    expect(screen.queryByText(/正在同步收件箱/)).toBeNull();
    expect(screen.getByText("项目进度")).toBeTruthy();
  });

  it.each([
    ["syncing", "正在同步收件箱…", "status", true],
    ["success", "同步成功，新增 3 封邮件", "status", false],
    ["error", "同步失败：请检查网络后重试", "alert", false],
  ])(
    "renders %s synchronization feedback in the shared inline row",
    (state, message, role, hasIcon) => {
      const { container } = renderMailList({
        messages: [firstMessage],
        hasFolderMessages: true,
        syncFeedback: { state, message },
      });

      const feedback = container.querySelector(".mail-sync-feedback");
      expect(feedback?.dataset.state).toBe(state);
      expect(feedback?.textContent).toBe(message);
      expect(feedback?.getAttribute("role")).toBe(role);
      expect(Boolean(feedback?.querySelector("svg"))).toBe(hasIcon);
    },
  );
});

describe("MailList controlled controls", () => {
  afterEach(cleanup);

  it("keeps the unread indicator separate from truncating sender text", () => {
    const { container } = renderMailList({ messages: [firstMessage] });
    const sender = container.querySelector(".mail-row__sender");

    expect(sender?.querySelector(":scope > .unread-dot")).toBeTruthy();
    expect(
      sender?.querySelector(":scope > .mail-row__sender-text")?.textContent,
    ).toBe("林然");
  });

  it("states the bounded search scope while retaining the established accessible name", async () => {
    const user = userEvent.setup();
    const onQueryChange = vi.fn();
    renderMailList({ onQueryChange });

    const search = screen.getByLabelText("搜索邮件");
    expect(search.placeholder).toBe("搜索已同步邮件");
    expect(search.getAttribute("aria-description")).toBe(
      "范围：当前账户的收件箱，已同步邮件信息和已缓存正文",
    );

    await user.type(search, "项目");
    expect(onQueryChange).toHaveBeenCalled();
  });

  it("hides the funnel by default and only exposes a working or accurately disabled control", async () => {
    const user = userEvent.setup();
    const onOpenFilters = vi.fn();
    const { rerenderMailList } = renderMailList();

    expect(screen.queryByRole("button", { name: "筛选邮件" })).toBeNull();

    rerenderMailList({ onOpenFilters });
    await user.click(screen.getByRole("button", { name: "筛选邮件" }));
    expect(onOpenFilters).toHaveBeenCalledOnce();

    rerenderMailList({
      onOpenFilters: null,
      filterDisabledReason: "此文件夹没有更多筛选条件",
    });
    expect(
      screen.getByRole("button", {
        name: "筛选邮件不可用：此文件夹没有更多筛选条件",
      }).disabled,
    ).toBe(true);
  });

  it("exposes a working list collapse action only when the capability is available", async () => {
    const user = userEvent.setup();
    const onCollapse = vi.fn();
    const { rerenderMailList } = renderMailList({ onCollapse });

    const collapse = screen.getByRole("button", {
      name: "收起邮件列表",
    });
    expect(collapse.getAttribute("aria-controls")).toBe("mail-list-panel");
    expect(collapse.getAttribute("aria-expanded")).toBe("true");
    expect(
      screen.getByRole("region", { name: "收件箱邮件列表" }).id,
    ).toBe("mail-list-panel");

    await user.click(collapse);
    expect(onCollapse).toHaveBeenCalledOnce();

    rerenderMailList({ onCollapse: null });
    expect(
      screen.queryByRole("button", { name: "收起邮件列表" }),
    ).toBeNull();
  });

  it("renders no dead controls when their callbacks are absent", () => {
    renderMailList({
      messages: [firstMessage],
      onFilterChange: null,
      onOpenFilters: null,
      onQueryChange: null,
      onSelect: null,
      onSync: null,
      onToggleStar: null,
      onLoadMore: null,
    });

    expect(screen.queryByRole("textbox")).toBeNull();
    expect(screen.queryByRole("button")).toBeNull();
    expect(screen.getByRole("list", { name: "邮件" })).toBeTruthy();
  });

  it("does not mark every row selected when legacy identity fields are absent", () => {
    const { container } = renderMailList({
      messages: [
        { ...firstMessage, id: undefined, uid: undefined },
        { ...secondMessage, id: undefined, uid: undefined },
      ],
      selectedMessageId: null,
      selectedMessage: null,
    });

    expect(
      Array.from(container.querySelectorAll(".mail-row")).every(
        (row) => row.dataset.selected === "false",
      ),
    ).toBe(true);
  });

  it("moves one shared selection surface to the active message", () => {
    let secondMessageTop = 276;
    let secondMessageOffsetTop = 76;
    const rect = (top, left, width, height) => ({
      bottom: top + height,
      height,
      left,
      right: left + width,
      top,
      width,
      x: left,
      y: top,
      toJSON: () => ({}),
    });
    const boundsSpy = vi
      .spyOn(Element.prototype, "getBoundingClientRect")
      .mockImplementation(function getBoundingClientRect() {
        if (this.classList?.contains("mail-list")) {
          return rect(200, 100, 420, 152);
        }
        if (this.dataset?.navigationKey === "message:mail-inbox-11") {
          return rect(200, 100, 420, 76);
        }
        if (this.dataset?.navigationKey === "message:mail-inbox-10") {
          return rect(secondMessageTop, 100, 420, 76);
        }
        return rect(0, 0, 0, 0);
      });
    const offsetTopSpy = vi
      .spyOn(HTMLElement.prototype, "offsetTop", "get")
      .mockImplementation(function offsetTop() {
        if (this.dataset?.navigationKey === "message:mail-inbox-10") {
          return secondMessageOffsetTop;
        }
        return 0;
      });
    const offsetWidthSpy = vi
      .spyOn(HTMLElement.prototype, "offsetWidth", "get")
      .mockImplementation(function offsetWidth() {
        return this.classList?.contains("mail-row") ? 420 : 0;
      });
    const offsetHeightSpy = vi
      .spyOn(HTMLElement.prototype, "offsetHeight", "get")
      .mockImplementation(function offsetHeight() {
        return this.classList?.contains("mail-row") ? 76 : 0;
      });

    try {
      const { rerenderMailList } = renderMailList({
        messages: [firstMessage, secondMessage],
        selectedMessage: firstMessage,
      });
      const list = screen.getByRole("list", { name: "邮件" });

      expect(list.dataset.selectionVisible).toBe("true");
      expect(
        list.style.getPropertyValue("--sliding-selection-y"),
      ).toBe("0px");
      expect(
        list.style.getPropertyValue("--sliding-selection-width"),
      ).toBe("420px");

      rerenderMailList({ selectedMessage: secondMessage });

      expect(
        list.style.getPropertyValue("--sliding-selection-y"),
      ).toBe("76px");
      expect(
        screen.getByRole("button", {
          name: "打开邮件：陈冬，会议安排",
        }).getAttribute("aria-current"),
      ).toBe("true");

      const scrollSurface = list.closest(".message-list");
      scrollSurface.scrollTop = 43;
      secondMessageTop = 352;
      secondMessageOffsetTop = 152;
      rerenderMailList({
        messages: [
          {
            ...firstMessage,
            id: "mail-inbox-12",
            uid: 12,
            subject: "刚刚收到的新邮件",
          },
          firstMessage,
          secondMessage,
        ],
        selectedMessage: secondMessage,
      });

      expect(
        list.style.getPropertyValue("--sliding-selection-y"),
      ).toBe("152px");
      expect(scrollSurface.scrollTop).toBe(43);
    } finally {
      offsetHeightSpy.mockRestore();
      offsetWidthSpy.mockRestore();
      offsetTopSpy.mockRestore();
      boundsSpy.mockRestore();
    }
  });

  it("keeps the selection at layout width while its parent is scaled", () => {
    const rect = (top, left, width, height) => ({
      bottom: top + height,
      height,
      left,
      right: left + width,
      top,
      width,
      x: left,
      y: top,
      toJSON: () => ({}),
    });
    const boundsSpy = vi
      .spyOn(Element.prototype, "getBoundingClientRect")
      .mockImplementation(function getBoundingClientRect() {
        if (this.classList?.contains("mail-list")) {
          return rect(200, 100, 394.8, 71.44);
        }
        if (this.classList?.contains("mail-row")) {
          return rect(200, 100, 394.8, 71.44);
        }
        return rect(0, 0, 0, 0);
      });
    const offsetWidthSpy = vi
      .spyOn(HTMLElement.prototype, "offsetWidth", "get")
      .mockImplementation(function offsetWidth() {
        return this.classList?.contains("mail-row") ? 420 : 0;
      });
    const offsetHeightSpy = vi
      .spyOn(HTMLElement.prototype, "offsetHeight", "get")
      .mockImplementation(function offsetHeight() {
        return this.classList?.contains("mail-row") ? 76 : 0;
      });

    try {
      renderMailList({
        messages: [firstMessage],
        selectedMessage: firstMessage,
      });
      const list = screen.getByRole("list", { name: "邮件" });

      expect(
        list.style.getPropertyValue("--sliding-selection-width"),
      ).toBe("420px");
      expect(
        list.style.getPropertyValue("--sliding-selection-height"),
      ).toBe("76px");
    } finally {
      offsetHeightSpy.mockRestore();
      offsetWidthSpy.mockRestore();
      boundsSpy.mockRestore();
    }
  });

  it("remembers scroll position per account and folder while new folders start at the top", () => {
    const positions = new Map();
    const getScrollTop = (key) => positions.get(key) ?? 0;
    const onScrollTopChange = (key, scrollTop) => {
      positions.set(key, scrollTop);
    };
    const { container, rerenderMailList } = renderMailList({
      scrollStateKey: "account-a:inbox",
      getScrollTop,
      onScrollTopChange,
    });
    const surface = container.querySelector(".message-list");

    surface.scrollTop = 180;
    fireEvent.scroll(surface);
    rerenderMailList({
      folderRole: "sent",
      scrollStateKey: "account-a:sent",
      getScrollTop,
      onScrollTopChange,
    });
    expect(surface.scrollTop).toBe(0);

    surface.scrollTop = 72;
    fireEvent.scroll(surface);
    rerenderMailList({
      folderRole: "inbox",
      scrollStateKey: "account-a:inbox",
      getScrollTop,
      onScrollTopChange,
    });
    expect(surface.scrollTop).toBe(180);

    rerenderMailList({
      folderRole: "inbox",
      scrollStateKey: "account-b:inbox",
      getScrollTop,
      onScrollTopChange,
    });
    expect(surface.scrollTop).toBe(0);
  });

  it("keeps an unavailable sync action disabled with a reason", () => {
    renderMailList({
      canSync: false,
      syncDisabledReason: "账户当前离线",
    });

    const sync = screen.getByRole("button", { name: "同步收件箱" });
    expect(sync.disabled).toBe(true);
  });
});

describe("MailList state distinctions", () => {
  afterEach(cleanup);

  it("distinguishes authoritative empty, query, filter, and capability states", () => {
    const { container, rerenderMailList } = renderMailList();
    expect(screen.queryByText("加载成功")).toBeNull();

    rerenderMailList({
      hasFolderMessages: true,
      query: "不存在",
    });
    expect(screen.getByText("没有匹配的已同步邮件")).toBeTruthy();
    expect(screen.queryByText("加载成功")).toBeNull();

    rerenderMailList({
      hasFolderMessages: true,
      query: "",
      filter: "unread",
    });
    expect(screen.getByText("没有符合当前筛选条件的邮件")).toBeTruthy();
    expect(screen.queryByText("加载成功")).toBeNull();

    rerenderMailList({
      folderRole: "archive",
      query: "",
      filter: "all",
      hasFolderMessages: false,
      loadState: { phase: "ready", completed: 0, total: null },
      loadMoreState: "complete",
      mailboxCapability: {
        role: "archive",
        status: "needs_creation_confirmation",
        retryable: true,
      },
    });
    expect(screen.queryByText("尚未设置归档文件夹")).toBeNull();
    expect(screen.queryByText("加载成功")).toBeNull();
    expect(container.querySelector(".mail-list-center-state")).toBeNull();
  });
});

describe("MailList pagination and semantics", () => {
  afterEach(cleanup);

  it("loads automatically near the bottom and shows bounded feedback only while pending", () => {
    const onLoadMore = vi.fn();
    const { container, rerenderMailList } = renderMailList({
      messages: [firstMessage],
      onLoadMore,
      loadMoreState: "idle",
    });
    const surface = container.querySelector(".message-list");
    Object.defineProperties(surface, {
      scrollHeight: { configurable: true, value: 800 },
      clientHeight: { configurable: true, value: 400 },
      scrollTop: { configurable: true, value: 350 },
    });

    fireEvent.scroll(surface);
    expect(onLoadMore).toHaveBeenCalledOnce();
    fireEvent.scroll(surface);
    expect(onLoadMore).toHaveBeenCalledOnce();
    expect(
      screen.queryByRole("button", { name: /加载更早邮件/ }),
    ).toBeNull();

    rerenderMailList({ loadMoreState: "loading" });
    const feedback = screen.getByRole("status", {
      name: "正在加载更多邮件",
    });
    expect(feedback.textContent).toBe("正在加载更多邮件…");
    expect(feedback.dataset.state).toBe("loading");
    expect(feedback.getAttribute("aria-busy")).toBe("true");
    expect(feedback.querySelector("svg")?.getAttribute("width")).toBe("14");
    expect(screen.getByText("项目进度")).toBeTruthy();
    expect(container.querySelector(".mail-pagination-notice")).toBeNull();
    rerenderMailList({
      messages: [firstMessage, secondMessage],
      loadMoreState: "idle",
    });
    expect(
      screen.queryByRole("status", { name: "正在加载更多邮件" }),
    ).toBeNull();
    expect(screen.getByText("会议安排")).toBeTruthy();
    expect(screen.queryByText("已加载 1 封")).toBeNull();

    fireEvent.scroll(surface);
    expect(onLoadMore).toHaveBeenCalledOnce();
    Object.defineProperty(surface, "scrollTop", {
      configurable: true,
      value: 100,
    });
    fireEvent.scroll(surface);
    Object.defineProperty(surface, "scrollTop", {
      configurable: true,
      value: 350,
    });
    fireEvent.scroll(surface);
    expect(onLoadMore).toHaveBeenCalledTimes(2);
  });

  it("does not retrigger while a still-visible sentinel reconnects after loading", () => {
    const callbacks = [];
    const onLoadMore = vi.fn();
    class MockIntersectionObserver {
      constructor(callback) {
        callbacks.push(callback);
      }

      observe() {}

      disconnect() {}
    }
    vi.stubGlobal("IntersectionObserver", MockIntersectionObserver);
    try {
      const { rerenderMailList } = renderMailList({
        messages: [firstMessage],
        onLoadMore,
        loadMoreState: "idle",
        scrollStateKey: "account-a:starred",
      });
      act(() => callbacks[0]([{ isIntersecting: true }]));
      expect(onLoadMore).toHaveBeenCalledOnce();

      rerenderMailList({ loadMoreState: "loading" });
      rerenderMailList({ loadMoreState: "idle" });
      act(() => callbacks.at(-1)([{ isIntersecting: true }]));
      expect(onLoadMore).toHaveBeenCalledOnce();

      act(() => callbacks.at(-1)([{ isIntersecting: false }]));
      act(() => callbacks.at(-1)([{ isIntersecting: true }]));
      expect(onLoadMore).toHaveBeenCalledTimes(2);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it("preserves rows and scroll while offering an explicit failed-page retry", () => {
    const onLoadMore = vi.fn();
    const { container, rerenderMailList } = renderMailList({
      messages: [firstMessage],
      loadMoreState: "idle",
      onLoadMore,
    });

    container.querySelector(".message-list").scrollTop = 120;
    rerenderMailList({ loadMoreState: "loading" });
    rerenderMailList({ loadMoreState: "retry" });
    expect(
      screen.queryByRole("status", { name: "正在加载更多邮件" }),
    ).toBeNull();
    expect(screen.getByRole("alert").textContent).toContain("更早的邮件加载失败");
    expect(screen.getByRole("button", { name: "打开邮件：林然，项目进度" })).toBeTruthy();
    expect(container.querySelector(".message-list").scrollTop).toBe(120);
    fireEvent.click(screen.getByRole("button", { name: "重试加载" }));
    expect(onLoadMore).toHaveBeenCalledTimes(1);
  });

  it("distinguishes offline and unavailable history without a persistent end card", () => {
    const { rerenderMailList } = renderMailList({
      messages: [firstMessage],
      loadMoreState: "offline",
    });
    expect(screen.getByText("当前离线，联网后刷新可继续加载更早的邮件")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "重试加载" })).toBeNull();

    rerenderMailList({ loadMoreState: "unavailable" });
    expect(screen.getByText("暂时无法加载更早的邮件，请刷新后重试")).toBeTruthy();

    rerenderMailList({ loadMoreState: "complete" });
    expect(
      screen.queryByText(/已显示全部|加载更早|正在加载更多/),
    ).toBeNull();
  });

  it("uses a normal list with native row buttons instead of a partial listbox", async () => {
    const user = userEvent.setup();
    const onSelect = vi.fn();
    renderMailList({
      messages: [firstMessage, secondMessage],
      onSelect,
    });

    expect(screen.getByRole("list", { name: "邮件" })).toBeTruthy();
    expect(screen.getAllByRole("listitem")).toHaveLength(2);
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(screen.queryByRole("option")).toBeNull();

    const open = screen.getByRole("button", {
      name: "打开邮件：林然，项目进度",
    });
    open.focus();
    await user.keyboard("{Enter}");
    expect(onSelect).toHaveBeenCalledWith(firstMessage);
  });

  it.each([
    ["numeric", 9007199254740993],
    ["empty", "   "],
  ])(
    "keeps a %s message id non-interactive instead of falling back to legacy identity",
    async (_label, id) => {
      const user = userEvent.setup();
      const onSelect = vi.fn();
      const onToggleStar = vi.fn();
      const invalidMessage = {
        ...firstMessage,
        id,
        uid: 99,
        mailbox: "INBOX",
      };
      renderMailList({
        messages: [invalidMessage],
        onSelect,
        onToggleStar,
      });

      const row = screen.getByRole("listitem");
      expect(
        screen.queryByRole("button", {
          name: "打开邮件：林然，项目进度",
        }),
      ).toBeNull();
      expect(
        screen.queryByRole("button", {
          name: "添加收藏：项目进度",
        }),
      ).toBeNull();

      await user.click(row);
      expect(onSelect).not.toHaveBeenCalled();
      expect(onToggleStar).not.toHaveBeenCalled();
    },
  );

  it("preserves native list semantics when only the legacy folder label is supplied", () => {
    renderMailList({
      folderRole: undefined,
      folderLabel: "收件箱",
      messages: [firstMessage],
    });

    expect(screen.getByRole("list", { name: "邮件" })).toBeTruthy();
    expect(screen.getByRole("listitem")).toBeTruthy();
    expect(screen.queryByRole("option")).toBeNull();
  });

  it("preserves the selected stable key when an older page is appended", () => {
    const { container, rerenderMailList } = renderMailList({
      messages: [firstMessage, secondMessage],
      selectedMessage: secondMessage,
    });
    const selectedBefore = container.querySelector(
      '[data-navigation-key="message:mail-inbox-10"]',
    );
    expect(selectedBefore?.dataset.selected).toBe("true");

    const older = {
      ...firstMessage,
      id: "mail-inbox-09",
      subject: "更早的邮件",
      sent_at: "2026-07-26T08:00:00.000Z",
    };
    rerenderMailList({
      messages: [firstMessage, secondMessage, older],
      selectedMessage: secondMessage,
    });

    const selectedAfter = container.querySelector(
      '[data-navigation-key="message:mail-inbox-10"]',
    );
    expect(selectedAfter).toBe(selectedBefore);
    expect(selectedAfter?.dataset.selected).toBe("true");
    expect(
      screen
        .getByRole("button", { name: "打开邮件：陈冬，会议安排" })
        .getAttribute("aria-current"),
    ).toBe("true");
  });
});
