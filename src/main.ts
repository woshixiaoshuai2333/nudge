import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";

/* =====================================================================
   催更 · Nudge —— 前端交互
   数据来自 Rust 侧 refresh 命令：winget list + 注册表 + sources.json 检查
   ===================================================================== */

const $ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document): T =>
  root.querySelector<T>(sel) as T;
const $$ = <T extends HTMLElement = HTMLElement>(sel: string, root: ParentNode = document): T[] =>
  Array.from(root.querySelectorAll<T>(sel));

const esc = (s: string): string =>
  s.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c] ?? c);

const aWin = $("#aWin");
const isTauri = "__TAURI_INTERNALS__" in window;

/* ---------- 窗口按钮（无边框标题栏） ---------- */
if (isTauri) {
  const appWindow = getCurrentWindow();

  $("#btnWinMin").addEventListener("click", () => void appWindow.minimize());
  $("#btnWinMax").addEventListener("click", () => void appWindow.toggleMaximize());
  $("#btnWinClose").addEventListener("click", () => void appWindow.close());

  const syncMaximized = async () => {
    const max = await appWindow.isMaximized();
    document.documentElement.dataset.maximized = max ? "true" : "false";
  };
  void appWindow.onResized(() => void syncMaximized());
  void syncMaximized();
}

/* ---------- 外链交给系统浏览器；data-demo 按钮统一弹 toast ---------- */
document.addEventListener("click", (e) => {
  const target = e.target as HTMLElement | null;

  const demo = target?.closest?.("[data-demo]") as HTMLElement | null;
  if (demo) {
    toast(demo.dataset.demo ?? "");
    return;
  }

  const link = target?.closest?.("a[href^='http']") as HTMLAnchorElement | null;
  if (!link) return;
  e.preventDefault();
  if (isTauri) void openUrl(link.href).catch(() => {});
  else window.open(link.href, "_blank");
});

/* ---------- toast ---------- */
let toastTimer: number | undefined;
function toast(msg: string) {
  const t = $("#toast");
  t.textContent = msg;
  t.classList.add("show");
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => t.classList.remove("show"), 2600);
}

const hhmm = () => {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, "0")}:${String(d.getMinutes()).padStart(2, "0")}`;
};

/* ---------- 与 Rust 侧对应的数据类型 ---------- */
type WingetRow = { name: string; id: string; version: string; available: string; source: string; icon?: string };
type AssetInfo = { name: string; size: number; url: string; digest: string };
type BlindStatus = "new" | "latest" | "error" | "hint" | "unmatched" | "unknown";
type BlindItem = {
  key: string;
  local: string;
  latest: string;
  status: BlindStatus;
  kind: string;
  detail: string;
  url: string;
  date: string;
  assets: AssetInfo[];
  error: string;
  location: string;
  updateUrl: string;
  matchedName: string;
  icon: string;
  pattern: string;
};
type IgnoreItem = { key: string; name: string };
type SourceDef =
  | { type: "github"; repo: string }
  | { type: "electron-feed"; url: string }
  | { type: "winget-hint"; id: string }
  | { type: "page"; url: string; pattern?: string }
  | { type: "web"; url: string }
  | { type: "exe"; url: string };
type Settings = {
  autoCheck: boolean;
  includePrerelease: boolean;
  githubToken: string;
  silentUpgrade: boolean;
  notify: boolean;
  scheduleOn: boolean;
  scheduleFreq: string;
  scheduleDay: string;
  scheduleTime: string;
};
type TodoItem = {
  name: string;
  version: string;
  publisher: string;
  location: string;
  updateUrl: string;
  guess: SourceDef | null;
  via: string;
  confidence: string;
  icon: string;
};
type InstalledItem = {
  name: string;
  version: string;
  publisher: string;
  location: string;
  icon: string;
  managed: string;
  available: string;
  wingetId: string;
};
type ScanResult = {
  wingetOk: boolean;
  wingetError: string;
  wingetTotal: number;
  registryTotal: number;
  sourcesError: string;
  upgradable: WingetRow[];
  blind: BlindItem[];
  todo: TodoItem[];
  ignored: IgnoreItem[];
  installed: InstalledItem[];
  mister: string;
};

let scan: ScanResult | null = null;
let lastChecked = "";

const KIND_LABEL: Record<string, string> = {
  github: "GitHub",
  "electron-feed": "Electron 清单",
  "winget-hint": "winget 有包",
  page: "网页",
  web: "官网",
  exe: "安装包版本",
};

/* ---------- 页面切换：更新 / 来源 / 设置 ---------- */
function showPage(name: string) {
  $$(".a-navitem").forEach((b) => b.classList.toggle("on", b.dataset.nav === name));
  $$(".a-page").forEach((p) => p.classList.toggle("on", p.dataset.page === name));
  closeDrawer();
  $("#modal").classList.remove("show");
}

$$(".a-navitem").forEach((b) => {
  b.addEventListener("click", () => showPage(b.dataset.nav ?? "update"));
});

/* ---------- 状态 ---------- */
type StateName = "idle" | "checking" | "allclear" | "failed";

function setState(name: StateName) {
  aWin.dataset.state = name;
  const btn = $<HTMLButtonElement>("#btnCheck");
  btn.textContent = name === "checking" ? "检查中…" : "检查更新";
  btn.disabled = name === "checking";
  $("#errDetail").classList.remove("show");
  applyStats();
  refreshSel();
}

function applyStats() {
  const w = scan?.upgradable.length ?? 0;
  const b = scan?.blind.length ?? 0;
  const n = scan?.blind.filter((x) => x.status === "new").length ?? 0;
  const t = scan?.todo.length ?? 0;

  $("#nWinget").textContent = String(w);
  $("#nBlind").textContent = String(b);
  $("#nNew").textContent = String(n);
  $("#nTodo").textContent = String(t);
  $("#pWinget").textContent = String(w);
  $("#pBlind").textContent = String(b);
  $("#pTodo").textContent = String(t);
  $("#wcount").textContent = String(w);

  $("#emptyText").textContent = `winget ${scan?.wingetTotal ?? 0} 项 · ${b} 个盲区刚刚都对过一遍，没有要更新的（${lastChecked || hhmm()}）`;
}

/* ---------- winget 可更新清单 ---------- */
type WRow = { el: HTMLElement; ck: HTMLInputElement; btn: HTMLButtonElement; id: string; name: string };
let wrows: WRow[] = [];
let upgrading = false;

function refreshSel() {
  const sel = wrows.filter((r) => r.ck.checked && !r.ck.disabled).length;
  const b = $<HTMLButtonElement>("#btnUpSel");
  b.textContent = `升级选中 (${sel})`;
  b.disabled = sel === 0 || aWin.dataset.state === "checking" || upgrading;

  const all = $<HTMLInputElement>("#ckAll");
  const enabled = wrows.filter((r) => !r.ck.disabled);
  const checked = enabled.filter((r) => r.ck.checked);
  all.checked = enabled.length > 0 && checked.length === enabled.length;
  all.indeterminate = checked.length > 0 && checked.length < enabled.length;
}

function renderWinget() {
  const rows = scan?.upgradable ?? [];
  $("#wrows").innerHTML = rows
    .map(
      (r) => `
      <div class="a-row wrow">
        <input class="ck" type="checkbox" />
        <div class="nm" title="${esc(r.name)}">${r.icon ? `<img class="appic" src="${r.icon}" alt="" />` : ""}${esc(r.name)}</div>
        <div class="vv">${esc(r.version)} → <b>${esc(r.available)}</b></div>
        <div class="src" title="${esc(r.id)}"><span class="a-chip">${esc(r.source || "winget")}</span>${esc(r.id)}</div>
        <div class="rop"><button class="a-btn upbtn">升级</button><button class="a-btn upignore" title="永不提醒这个更新（设置里可恢复）">忽略</button></div>
      </div>`
    )
    .join("");

  wrows = $$("#wrows .wrow").map((el, i) => ({
    el,
    ck: $<HTMLInputElement>(".ck", el),
    btn: $<HTMLButtonElement>(".upbtn", el),
    id: rows[i].id,
    name: rows[i].name,
  }));

  wrows.forEach((r) => {
    r.ck.addEventListener("change", refreshSel);
    r.btn.addEventListener("click", () => void upgradeOneAndRefresh(r));
    $<HTMLButtonElement>(".upignore", r.el).addEventListener("click", () => void ignoreItem(r.id, r.name));
  });
}

/* ---------- 升级：真跑 `winget upgrade --silent` ---------- */
type UpgradeOutcome = { id: string; ok: boolean; code: number; output: string; verified?: boolean };
type UpgradeResult = "ok" | "verified" | "fail";

function lastLine(s: string): string {
  const lines = s
    .split(/\r?\n/)
    .map((l) => l.trim())
    .filter(Boolean);
  const t = lines.length ? lines[lines.length - 1] : "未知错误";
  return t.length > 80 ? t.slice(0, 80) + "…" : t;
}

/* winget 常见退出码 → 人话（查自 winget 的 returnCodes 文档） */
const WINGET_ERR: Record<number, string> = {
  0x8a150001: "winget 内部错误",
  0x8a150003: "winget 执行命令失败",
  0x8a150006: "安装器启动失败（可能 UAC 被取消，或安装器本身报错）",
  0x8a150008: "下载安装包失败",
  0x8a150010: "winget 找不到适合这台电脑的安装包（架构 / 安装范围不匹配）",
  0x8a150011: "安装包哈希和 winget 清单对不上（官方刚换了文件），过会儿再试",
  0x8a15002b: "winget 说这个更新「不适用」：多半是本地这份的安装方式跟仓库里的安装包对不上（换过渠道 / 旧版安装）→ 建议忽略，或卸载后用 winget 重装",
  0x8a150030: "卸载旧版本失败",
  0x8a150049: "MSI 安装器执行失败",
  0x8a15005f: "这个包要手动指定安装位置，静默装不了",
  0x8a15008e: "winget 说安装方式对不上：仓库里这个包标的安装类型（比如 portable）和本机这份的安装方式不一致 → 上游清单可能标错了，建议忽略或去官网手动更新",
  0x8a150114: "这个安装器不支持覆盖升级已有版本",
};

function wingetCodeHex(code: number): string {
  return "0x" + (code >>> 0).toString(16).toUpperCase().padStart(8, "0");
}

/** 把 winget 的失败原因翻成人话：认识的错误码给解释，不认识就给 winget 最后一行输出 + 错误码 */
function explainUpgradeError(code: number, output: string): string {
  const known = WINGET_ERR[code >>> 0];
  if (known) return `${known}（${wingetCodeHex(code)}）`;
  const last = lastLine(output);
  return code ? `${last}（${wingetCodeHex(code)}）` : last;
}

async function upgradeOne(r: WRow): Promise<UpgradeResult> {
  r.el.classList.add("busy");
  r.ck.disabled = true;
  r.btn.disabled = true;
  r.btn.innerHTML = '<span class="spin"></span>升级中…';

  let out: UpgradeOutcome;
  try {
    out = await invoke<UpgradeOutcome>("upgrade", { id: r.id });
  } catch (e) {
    out = { id: r.id, ok: false, code: -1, output: String(e) };
  }

  if (out.ok) {
    r.el.classList.remove("busy");
    r.el.classList.add("done");
    r.ck.checked = false;
    r.ck.disabled = true;
    r.btn.disabled = true;
    r.btn.textContent = "✓ 已升级";
    return out.verified ? "verified" : "ok";
  }

  r.el.classList.remove("busy");
  r.ck.disabled = false;
  r.btn.disabled = false;
  r.btn.textContent = "重试";
  console.warn(`[winget] ${r.id} 升级失败`, out.code, out.output);
  toast(`✗ ${r.name} 升级失败：${explainUpgradeError(out.code, out.output)}`);
  return "fail";
}

async function upgradeOneAndRefresh(r: WRow) {
  if (upgrading) return;
  upgrading = true;
  let res: UpgradeResult = "fail";
  try {
    res = await upgradeOne(r);
  } finally {
    upgrading = false;
  }
  if (res !== "fail") {
    toast(
      res === "verified"
        ? `✓ ${r.name} 升级完成（winget 报了错，但复检确认新版已经装上了）`
        : `✓ ${r.name} 升级完成`
    );
    await new Promise((res) => setTimeout(res, 800));
    await refresh();
  }
}

async function upgradeSelected() {
  if (upgrading) return;
  const sel = wrows.filter((r) => r.ck.checked && !r.ck.disabled);
  if (!sel.length) return;

  upgrading = true;
  const btn = $<HTMLButtonElement>("#btnUpSel");
  btn.disabled = true;

  let okN = 0;
  let failN = 0;
  for (let i = 0; i < sel.length; i++) {
    btn.textContent = `升级中 ${i + 1}/${sel.length}`;
    const ok = await upgradeOne(sel[i]);
    if (ok !== "fail") okN++;
    else failN++;
  }

  toast(`✓ 升级完成：成功 ${okN} 项` + (failN ? `，失败 ${failN} 项` : ""));
  upgrading = false;
  await refresh();
}

/* ---------- 盲区清单 ---------- */
function shortErr(e: string): string {
  if (e.includes("404")) return "查不到（404）";
  if (e.includes("403")) return "被限流（403）";
  if (e.includes("超时") || /timeout/i.test(e)) return "超时";
  if (e.includes("连不上")) return "连不上";
  return "查不到";
}

function blindRowHTML(it: BlindItem): string {
  const chipCls = it.kind === "electron-feed" ? "a-chip el" : "a-chip";
  const verHtml = it.local
    ? `<span class="bver">${esc(it.local)} → <b class="${it.status === "new" ? "hot" : ""}">${esc(it.latest || "—")}</b></span>`
    : `<span class="bver">${esc(it.latest || "—")}</span>`;

  const srcBtn = `<button class="a-btn" data-src="${esc(it.key)}">来源</button>`;
  let pill = "";
  let acts = "";

  if (it.kind === "web") {
    // web 类型只是「给你一个官网链接」：不比对版本，直接引导去官网下载
    pill = `<span class="bst warn">去官网下载</span>`;
    acts =
      (it.url ? `<a class="a-btn" href="${esc(it.url)}" target="_blank" rel="noopener">打开官网 ↗</a>` : "") +
      srcBtn;
  } else {
  switch (it.status) {
    case "new":
      pill = `<span class="bst new">有新版本</span>`;
      acts = (it.url ? `<a class="a-btn" href="${esc(it.url)}" target="_blank" rel="noopener">打开发布页 ↗</a>` : "") + srcBtn;
      break;
    case "latest":
      pill = `<span class="bst ok">已最新</span>`;
      acts = srcBtn;
      break;
    case "hint":
      pill = `<span class="bst warn">建议转 winget</span>`;
      acts = srcBtn;
      break;
    case "unmatched":
      pill = `<span class="bst warn">本机没找到</span>`;
      acts = srcBtn;
      break;
    case "error":
      pill = `<span class="bst err" title="${esc(it.error)}">${esc(shortErr(it.error))}</span>`;
      acts = `<button class="a-btn" data-retry>重试</button>` + srcBtn;
      break;
    default:
      pill = `<span class="bst warn">未检查</span>`;
      acts = srcBtn;
  }
  }

  return `
    <div class="brow2" data-key="${esc(it.key)}">
      <div class="bnm">${it.icon ? `<img class="appic" src="${it.icon}" alt="" />` : ""}${esc(it.key)} ${verHtml}</div>
      <div class="bsrc" title="${esc(it.detail)}"><span class="${chipCls}">${KIND_LABEL[it.kind] ?? esc(it.kind)}</span>${esc(it.detail)}</div>
      <div>${pill}</div>
      <div class="bacts">${acts}<button class="a-btn" data-ignore="${esc(it.key)}" title="永不提醒这个更新（设置里可恢复）">忽略</button></div>
    </div>`;
}

function renderBlind() {
  const items = scan?.blind ?? [];
  $("#brows").innerHTML = items.map(blindRowHTML).join("");
  $("#blindTitle").textContent = `winget 管不到的 · ${items.length} 个盲区`;

  $$("#brows [data-src]").forEach((b) => b.addEventListener("click", () => openDrawer(b.dataset.src ?? "")));
  $$("#brows [data-retry]").forEach((b) => b.addEventListener("click", () => void refresh()));
  $$("#brows [data-ignore]").forEach((b) =>
    b.addEventListener("click", () => void ignoreItem(b.dataset.ignore ?? "", b.dataset.ignore ?? ""))
  );
}

/* ---------- 待补来源：winget 和 sources.json 都没管到的软件，自动找源猜一猜 ---------- */
const VIA_LABEL: Record<string, string> = {
  "url-updateinfo": "URLUpdateInfo",
  "app-update.yml": "app-update.yml",
  "url-info-about": "官网链接",
  "github-search": "GitHub 搜的",
};

function guessDetail(g: SourceDef): string {
  if (g.type === "github") return g.repo;
  if (g.type === "winget-hint") return g.id;
  return g.url.replace(/^https?:\/\//, "");
}

function todoRowHTML(t: TodoItem, i: number): string {
  const ver = t.version ? `<span class="bver">${esc(t.version)}</span>` : "";
  let src = `<div class="bsrc muted">没找到现成来源，得手填</div>`;
  let pill = `<span class="bst warn">待补</span>`;
  let acts = "";
  if (t.guess) {
    const detail = guessDetail(t.guess);
    src = `<div class="bsrc" title="${esc(detail)}"><span class="a-chip">${esc(VIA_LABEL[t.via] ?? t.via)}</span>${esc(detail)}</div>`;
    pill = t.confidence === "high" ? `<span class="bst ok">找到来源</span>` : `<span class="bst warn">猜的</span>`;
    acts += `<button class="a-btn accent" data-use="${i}">用这个来源</button>`;
  } else {
    acts += `<button class="a-btn" data-manual="${i}">手动补</button>`;
  }
  acts += `<button class="a-btn" data-todo-ignore="${i}" title="不再提示这个软件">忽略</button>`;
  return `
    <div class="brow2 trow">
      <div class="bnm">${t.icon ? `<img class="appic" src="${t.icon}" alt="" />` : ""}${esc(t.name)} ${ver}</div>
      ${src}
      <div>${pill}</div>
      <div class="bacts">${acts}</div>
    </div>`;
}

function renderTodo() {
  const items = scan?.todo ?? [];
  $("#todoTitle").textContent = `待补来源 · ${items.length} 个 winget 和 sources.json 都没管到的`;
  const box = $("#trows");
  if (!items.length) {
    box.innerHTML = `<div class="tempty">没有待补来源 —— 本机软件 winget 和 sources.json 都覆盖到了</div>`;
    return;
  }
  box.innerHTML = items.map((t, i) => todoRowHTML(t, i)).join("");
  $$("#trows [data-use]").forEach((b) =>
    b.addEventListener("click", () => void useGuess(scan?.todo[Number(b.dataset.use)]))
  );
  $$("#trows [data-todo-ignore]").forEach((b) =>
    b.addEventListener("click", () => {
      const t = scan?.todo[Number(b.dataset.todoIgnore)];
      if (t) void ignoreItem(t.name, t.name);
    })
  );
  $$("#trows [data-manual]").forEach((b) =>
    b.addEventListener("click", () => {
      const t = scan?.todo[Number(b.dataset.manual)];
      if (t) openModal(t.name);
    })
  );
}

async function useGuess(t: TodoItem | undefined) {
  if (!t || !t.guess) return;
  try {
    await invoke("add_source", { key: t.name, def: t.guess });
    toast(`已写入 sources.json：${t.name}，重新检查中…`);
    await refresh();
  } catch (e) {
    toast("写入 sources.json 失败：" + String(e));
  }
}

/* ---------- 忽略名单（永不提醒） ---------- */
async function ignoreItem(key: string, name: string) {
  try {
    await invoke("ignore_item", { key, name });
    if (scan) {
      scan.upgradable = scan.upgradable.filter((r) => r.id !== key);
      scan.blind = scan.blind.filter((b) => b.key !== key);
      scan.todo = scan.todo.filter((t) => t.name !== key);
      if (!scan.ignored.some((x) => x.key === key)) scan.ignored.push({ key, name });
    }
    renderAll();

    const idle = aWin.dataset.state === "idle";
    const left =
      (scan?.upgradable.length ?? 0) + (scan?.blind.some((b) => b.status === "new") ? 1 : 0) + (scan?.todo.length ?? 0);
    if (idle && left === 0) setState("allclear");
    else applyStats();

    toast(`已忽略：${name}（设置 → 已忽略的更新 里可恢复）`);
  } catch (e) {
    toast("忽略失败：" + String(e));
  }
}

async function unignoreItem(key: string) {
  try {
    await invoke("unignore_item", { key });
    if (scan) scan.ignored = scan.ignored.filter((x) => x.key !== key);
    renderIgnored();
    toast("已恢复提醒，重新检查中…");
    await refresh();
  } catch (e) {
    toast("恢复失败：" + String(e));
  }
}

function renderIgnored() {
  const el = $("#ignoredList");
  if (!el) return;
  const list = scan?.ignored ?? [];
  if (!list.length) {
    el.innerHTML = `<div class="setrow"><div class="sdesc">还没有忽略任何更新</div></div>`;
    return;
  }
  el.innerHTML = list
    .map(
      (x) => `
      <div class="setrow">
        <div><div class="sname">${esc(x.name)}</div><div class="sdesc">${esc(x.key)}</div></div>
        <div class="r"><button class="a-btn" data-unignore="${esc(x.key)}">恢复提醒</button></div>
      </div>`
    )
    .join("");
  $$("#ignoredList [data-unignore]").forEach((b) =>
    b.addEventListener("click", () => void unignoreItem(b.dataset.unignore ?? ""))
  );
}

/* ---------- 来源页 ---------- */
function defLine(it: BlindItem): string {
  switch (it.kind) {
    case "github":
      return `{ "type": "github", "repo": "${it.detail}" }`;
    case "electron-feed":
      return `{ "type": "electron-feed", "url": "${it.url}" }`;
    case "winget-hint":
      return `{ "type": "winget-hint", "id": "${it.detail}" }`;
    case "page":
      return it.pattern
        ? `{ "type": "page", "url": "${it.url}", "pattern": "${it.pattern}" }`
        : `{ "type": "page", "url": "${it.url}" }`;
    case "exe":
      return `{ "type": "exe", "url": "${it.url}" }`;
    default:
      return `{ "type": "web", "url": "${it.url}" }`;
  }
}

function renderSourcesPage() {
  const items = scan?.blind ?? [];
  $("#srcMeta").textContent = `sources.json · ${items.length} 条${scan?.sourcesError ? " · 读取失败" : " · 全在本地"}`;

  $("#srcrows").innerHTML = items
    .map((it) => {
      const chipCls = it.kind === "electron-feed" ? "a-chip el" : "a-chip";
      const health =
        it.status === "error"
          ? `<span class="bst err">异常</span>`
          : it.status === "unmatched"
            ? `<span class="bst warn">本机没找到</span>`
            : it.status === "hint"
              ? `<span class="bst warn">建议转 winget</span>`
              : `<span class="bst ok">正常</span>`;
      return `
      <div class="srcrow">
        <div class="sn">${esc(it.key)} <small>${esc(it.local || "—")}</small></div>
        <div class="ssrc"><span class="${chipCls}">${KIND_LABEL[it.kind] ?? esc(it.kind)}</span>${esc(it.detail)}</div>
        <div>${health}</div>
        <div class="sres">${esc(it.latest || "—")}</div>
        <div class="sact">
          ${it.kind === "winget-hint" ? "" : `<button class="a-btn" data-edit-src="${esc(it.key)}">编辑</button>`}
          <button class="a-btn" data-retry>重查</button>
          <button class="a-btn" data-del-src="${esc(it.key)}">删</button>
        </div>
      </div>`;
    })
    .join("");

  $$("#srcrows [data-retry]").forEach((b) => b.addEventListener("click", () => void refresh()));
  $$("#srcrows [data-edit-src]").forEach((b) =>
    b.addEventListener("click", () => {
      const it = scan?.blind.find((x) => x.key === b.dataset.editSrc);
      if (it) openEdit(it);
    })
  );
  $$("#srcrows [data-del-src]").forEach((b) =>
    b.addEventListener("click", () => void confirmDeleteSource(b as HTMLButtonElement))
  );

  const obj: Record<string, unknown> = {};
  for (const it of items) {
    switch (it.kind) {
      case "github":
        obj[it.key] = { type: "github", repo: it.detail };
        break;
      case "electron-feed":
        obj[it.key] = { type: "electron-feed", url: it.url };
        break;
      case "winget-hint":
        obj[it.key] = { type: "winget-hint", id: it.detail };
        break;
      case "page":
        obj[it.key] = it.pattern
          ? { type: "page", url: it.url, pattern: it.pattern }
          : { type: "page", url: it.url };
        break;
      case "exe":
        obj[it.key] = { type: "exe", url: it.url };
        break;
      default:
        obj[it.key] = { type: "web", url: it.url };
    }
  }
  $("#srcJson").textContent = JSON.stringify(obj, null, 2);
}

/* ---------- 已装软件页：本机所有软件的版本一览 ---------- */
let appQuery = "";

function renderApps() {
  const rows = scan?.installed ?? [];
  const q = appQuery.trim().toLowerCase();
  const list = q
    ? rows.filter((r) => r.name.toLowerCase().includes(q) || (r.publisher || "").toLowerCase().includes(q))
    : rows;
  const meta = $("#appMeta");
  if (meta) meta.textContent = `共 ${rows.length} 个${q ? ` · 搜到 ${list.length} 个` : ""}`;

  const box = $("#approws");
  if (!box) return;
  if (!list.length) {
    box.innerHTML =
      rows.length === 0
        ? `<div class="tempty">还没有扫过——去「更新」页点一下「检查更新」，这里就会列出本机所有软件和版本</div>`
        : `<div class="tempty">没有匹配「${esc(appQuery)}」的软件</div>`;
    return;
  }
  box.innerHTML = list
    .map((r) => {
      const tag = r.available
        ? `<span class="bst warn" title="winget 里有新版 ${esc(r.available)}">有新版 ${esc(r.available)}</span>`
        : r.managed === "winget"
          ? `<span class="bst ok" title="${esc(r.wingetId)}">winget 管</span>`
          : `<span class="a-chip">注册表</span>`;
      return `
      <div class="approw">
        <div class="anm" title="${esc(r.name)}">${r.icon ? `<img class="appic" src="${r.icon}" alt="" />` : ""}<span>${esc(r.name)}</span></div>
        <div class="aver">${esc(r.version || "—")}</div>
        <div class="atag">${tag}</div>
        <div class="aloc" title="${esc(r.location || "")}">${esc(r.location || "—")}</div>
      </div>`;
    })
    .join("");
}

/* ---------- 来源页：删来源（点两下确认）/ 编辑 ---------- */
async function confirmDeleteSource(btn: HTMLButtonElement) {
  const key = btn.dataset.delSrc ?? "";
  if (btn.dataset.armed !== "1") {
    btn.dataset.armed = "1";
    btn.textContent = "确定删？";
    window.setTimeout(() => {
      if (btn.isConnected) {
        btn.dataset.armed = "";
        btn.textContent = "删";
      }
    }, 3000);
    return;
  }
  try {
    await invoke("remove_source", { key });
    toast(`已删掉来源：${key}，重新检查中…`);
    await refresh();
  } catch (e) {
    toast("删除失败：" + String(e));
  }
}

function defFromBlind(it: BlindItem): SourceDef | null {
  switch (it.kind) {
    case "github":
      return { type: "github", repo: it.detail };
    case "electron-feed":
      return { type: "electron-feed", url: it.url };
    case "page":
      return { type: "page", url: it.url, pattern: it.pattern || undefined };
    case "web":
      return { type: "web", url: it.url };
    case "exe":
      return { type: "exe", url: it.url };
    default:
      return null;
  }
}

function openEdit(it: BlindItem) {
  const def = defFromBlind(it);
  if (!def) {
    toast("这类来源改不了，删了重补吧");
    return;
  }
  openModal(it.key, def);
}

/* ---------- 来源抽屉（用的是真数据） ---------- */
const drawer = $("#drawer");
const dBody = $("#dBody");
const dTitle = $("#dTitle");

function drawerHTML(it: BlindItem): string {
  let h = "";
  h += `<div class="dver">本地 <b>${esc(it.local || "—")}</b> → 最新 <b class="${it.status === "new" ? "hot" : ""}">${esc(it.latest || "—")}</b> <span class="ddate">${esc(it.date || "")}</span></div>`;
  h += `<div class="dsrc"><span class="a-chip ${it.kind === "electron-feed" ? "el" : ""}">${KIND_LABEL[it.kind] ?? esc(it.kind)}</span> `;
  if (it.url) h += `<a href="${esc(it.url)}" target="_blank" rel="noopener">${esc(it.url.replace(/^https?:\/\//, ""))} ↗</a>`;
  h += `</div>`;

  h += `<div class="dsec">sources.json 里怎么写的</div>`;
  h += `<ol class="dsteps"><li class="${it.status === "error" ? "miss" : "hit"}">${it.status === "error" ? "✗" : "✓"} ${esc(defLine(it))}</li></ol>`;

  h += `<div class="dsec">本机</div><ul class="dassets">`;
  h += `<li>注册表显示名：${esc(it.matchedName || "（没匹配到）")}</li>`;
  if (it.local) h += `<li>版本：${esc(it.local)}</li>`;
  if (it.location) h += `<li>安装位置：${esc(it.location)}</li>`;
  if (it.updateUrl) h += `<li>URLUpdateInfo：${esc(it.updateUrl)}</li>`;
  h += `</ul>`;

  if (it.assets.length) {
    const viaMister = !!scan?.mister;
    h += `<div class="dsec">安装包附件${viaMister ? " · 走 Mister 多连接" : ""}</div><ul class="dassets">`;
    it.assets.forEach((a) => {
      const size = a.size ? " · " + fmtSize(a.size) : "";
      const algo = a.digest ? a.digest.split(":")[0].toUpperCase().replace("SHA", "SHA-") : "";
      const chk = a.digest
        ? `<span class="dchk" title="下载完按 ${algo} 校验：${esc(a.digest)}">${algo}</span>`
        : "";
      h += `<li class="asset"><span title="${esc(a.name)}">${esc(a.name)}${size}</span>${chk}`;
      if (a.url) {
        h += `<button class="a-btn dlbtn" data-dl-url="${esc(a.url)}" data-dl-name="${esc(a.name)}" data-dl-digest="${esc(a.digest ?? "")}">${viaMister ? "Mister 下载" : "下载"}</button>`;
      }
      h += `</li>`;
    });
    h += `</ul>`;
  }

  if (it.error) h += `<div class="dnote">检查失败：${esc(it.error)}</div>`;
  if (it.status === "hint")
    h += `<div class="dnote">winget 源里已经有 ${esc(it.detail)} 这个包，建议卸掉官网版转 winget 管。 <button class="a-btn" data-open-guide>怎么转？看教程</button></div>`;
  if (it.status === "unmatched") h += `<div class="dnote">本机注册表里没找到这个名字的软件（按名字匹配的），先不检查。</div>`;
  return h;
}

function openDrawer(key: string) {
  const it = scan?.blind.find((b) => b.key === key);
  if (!it) return;
  dTitle.textContent = "来源详情";
  dBody.innerHTML = drawerHTML(it);
  drawer.classList.add("open");
  drawer.setAttribute("aria-hidden", "false");
}

function closeDrawer() {
  drawer.classList.remove("open");
  drawer.setAttribute("aria-hidden", "true");
}

$("#dClose").addEventListener("click", closeDrawer);
dBody.addEventListener("click", (e) => {
  const t = e.target as HTMLElement | null;
  if (t?.getAttribute?.("data-cand")) {
    toast("已确认来源 ✓");
    closeDrawer();
    return;
  }
  if (t?.closest?.("[data-open-guide]")) {
    openGuide();
    return;
  }
  const dl = t?.closest?.("[data-dl-url]") as HTMLButtonElement | null;
  if (dl) {
    void startDownload(dl);
    return;
  }
  const rv = t?.closest?.("[data-reveal]") as HTMLButtonElement | null;
  if (rv) {
    void invoke("reveal", { path: rv.dataset.reveal ?? "" });
  }
});

/* ---------- 盲区安装包下载（带进度事件） ---------- */
function fmtSize(bytes: number): string {
  if (bytes >= 1024 * 1024) return (bytes / 1048576).toFixed(1) + " MB";
  return Math.max(1, Math.round(bytes / 1024)) + " KB";
}

type DownloadOutcome = {
  ok: boolean;
  cancelled: boolean;
  path: string;
  message: string;
  via: string;
  /** "ok" | "mismatch" | "none" | "error" | "" */
  verify: string;
  expected: string;
  actual: string;
};
const downloading = new Set<string>();

/* 底部下载任务条状态 */
let dlNow: { name: string } | null = null;

function dlBarShow(name: string) {
  dlNow = { name };
  $("#dlName").textContent = name;
  $("#dlStats").textContent = "准备中…";
  $("#dlFill").style.width = "0%";
  const c = $<HTMLButtonElement>("#dlCancel");
  c.textContent = "取消";
  c.disabled = false;
  $("#dlBar").classList.add("show");
}

function dlBarHide() {
  dlNow = null;
  $("#dlBar").classList.remove("show");
}

function fmtSpeed(bps: number): string {
  if (bps >= 1048576) return (bps / 1048576).toFixed(1) + " MB/s";
  if (bps >= 1024) return Math.round(bps / 1024) + " KB/s";
  return Math.round(bps) + " B/s";
}

async function startDownload(btn: HTMLButtonElement) {
  const name = btn.dataset.dlName ?? "";
  const url = btn.dataset.dlUrl ?? "";
  const digest = btn.dataset.dlDigest ?? "";
  if (!name || !url || downloading.has(name)) return;

  downloading.add(name);
  btn.disabled = true;
  btn.textContent = "下载中…";
  dlBarShow(name);

  try {
    const out = await invoke<DownloadOutcome>("download_asset", { url, name, mister: scan?.mister ?? "", digest });
    dlBarHide();
    if (out.ok) {
      if (out.verify === "mismatch") {
        // 摘要对不上：不把它当成功，保留按钮让用户重下
        toast(`✗ ${name} 校验不一致：摘要对不上，文件可能没下全或被改过，建议重下`);
        btn.disabled = false;
        btn.textContent = "校验失败 · 重下";
        return;
      }
      toast(
        out.verify === "ok"
          ? `✓ 已下载并通过校验：${name}`
          : out.verify === "error"
            ? `已下载：${name}（校验时读文件出错，没核对成）`
            : `✓ 已下载：${name}（该来源没给摘要，未校验）`,
      );
      btn.disabled = false;
      btn.textContent = out.verify === "ok" ? "已校验 · 打开文件夹" : "打开文件夹";
      btn.dataset.reveal = out.path;
      delete btn.dataset.dlUrl;
      delete btn.dataset.dlName;
      delete btn.dataset.dlDigest;
    } else if (out.cancelled) {
      toast("已取消（已下载部分保留，再点一次可继续）");
      btn.disabled = false;
      btn.textContent = "继续下载";
    } else {
      toast(`✗ 下载失败：${out.message}`);
      btn.disabled = false;
      btn.textContent = "重试";
    }
  } catch (e) {
    dlBarHide();
    toast(`✗ 下载失败：${String(e)}`);
    btn.disabled = false;
    btn.textContent = "重试";
  } finally {
    downloading.delete(name);
  }
}

$("#dlCancel").addEventListener("click", () => {
  if (!dlNow) return;
  const c = $<HTMLButtonElement>("#dlCancel");
  c.disabled = true;
  c.textContent = "取消中…";
  void invoke("cancel_download", { name: dlNow.name });
});

if (isTauri) {
  void listen<{ name: string; got: number; total: number; speed: number }>("download-progress", (ev) => {
    const { name, got, total, speed } = ev.payload;

    document.querySelectorAll<HTMLButtonElement>(".dlbtn").forEach((b) => {
      if (b.dataset.dlName === name) {
        b.textContent = total > 0 ? `下载中 ${Math.floor((got / total) * 100)}%` : "下载中…";
      }
    });

    if (dlNow && dlNow.name === name) {
      const pct = total > 0 ? Math.min(100, Math.floor((got / total) * 100)) : 0;
      $("#dlFill").style.width = pct + "%";
      $("#dlStats").textContent =
        total > 0
          ? `${fmtSize(got)} / ${fmtSize(total)} · ${fmtSpeed(speed ?? 0)} · ${pct}%`
          : `已下 ${fmtSize(got)} · 正在获取大小…`;
    }
  });
}

/* ---------- 勾选 / 全选 / 升级按钮 ---------- */
$("#ckAll").addEventListener("change", (e) => {
  const on = (e.target as HTMLInputElement).checked;
  wrows.forEach((r) => {
    if (!r.ck.disabled) r.ck.checked = on;
  });
  refreshSel();
});

$("#btnUpSel").addEventListener("click", () => void upgradeSelected());

/* ---------- 全部 / winget / 盲区 切换 ---------- */
$$("#pivot span").forEach((s) => {
  s.addEventListener("click", () => {
    $$("#pivot span").forEach((x) => x.classList.remove("on"));
    s.classList.add("on");
    $("#listWrap").dataset.tab = s.dataset.p ?? "all";
  });
});

/* ---------- 已装软件页：搜索框 ---------- */
$("#appSearch").addEventListener("input", (e) => {
  appQuery = (e.target as HTMLInputElement).value;
  renderApps();
});

/* ---------- 教程弹窗：怎么把软件交给 winget 管 ---------- */
const guideModal = $("#guideModal");
function openGuide() {
  guideModal.classList.add("show");
}
function closeGuide() {
  guideModal.classList.remove("show");
}
$("#btnGuide").addEventListener("click", openGuide);
$("#guideClose").addEventListener("click", closeGuide);
$("#guideOk").addEventListener("click", closeGuide);
guideModal.addEventListener("click", (e) => {
  if (e.target === guideModal) closeGuide();
});

/* ---------- 错误信息 ---------- */
function fillError(r: ScanResult) {
  $("#errSummary").textContent = `${r.wingetError || "winget 没有响应"} · 下面还是上次成功的结果`;

  const lines = [`winget list → ${r.wingetError || "OK"}`];
  if (r.sourcesError) lines.push(`sources.json → ${r.sourcesError}`);
  for (const b of r.blind.filter((x) => x.status === "error").slice(0, 3)) {
    lines.push(`${b.key} → ${b.error}`);
  }
  $("#errDetail").innerHTML = lines.map(esc).join("<br>");
}

/* ---------- 主流程：检查更新 ---------- */
let refreshing = false;

function renderAll() {
  renderWinget();
  renderBlind();
  renderTodo();
  renderSourcesPage();
  renderApps();
  renderIgnored();
  applyStats();
}

async function refresh() {
  if (refreshing || upgrading) return;
  refreshing = true;
  const prev = scan;

  setState("checking");
  $("#aLast").textContent = "检查中…";

  try {
    const r = await invoke<ScanResult>("refresh");
    scan = r;
    lastChecked = hhmm();

    renderAll();

    if (!r.wingetOk) {
      fillError(r);
      setState("failed");
    } else if (r.upgradable.length === 0 && !r.blind.some((b) => b.status === "new") && r.todo.length === 0) {
      setState("allclear");
    } else {
      setState("idle");
    }

    $("#aLast").textContent = `上次检查 ${lastChecked}`;
    const nNew = r.blind.filter((b) => b.status === "new").length;
    toast(`检查完成：winget ${r.upgradable.length} 个可更新 · 盲区 ${nNew} 个有新版本`);
  } catch (e) {
    console.error(e);
    scan = prev;
    const err: ScanResult = {
      wingetOk: false,
      wingetError: String(e),
      wingetTotal: prev?.wingetTotal ?? 0,
      registryTotal: prev?.registryTotal ?? 0,
      sourcesError: "",
      upgradable: prev?.upgradable ?? [],
      blind: prev?.blind ?? [],
      todo: prev?.todo ?? [],
      ignored: prev?.ignored ?? [],
      installed: prev?.installed ?? [],
      mister: prev?.mister ?? "",
    };
    fillError(err);
    setState("failed");
    $("#aLast").textContent = lastChecked ? `上次检查 ${lastChecked}` : "还没检查成功过";
  } finally {
    refreshing = false;
  }
}

$("#btnCheck").addEventListener("click", () => void refresh());
$("#btnRecheck").addEventListener("click", () => void refresh());
$("#btnErrRetry").addEventListener("click", () => void refresh());
$("#btnErrDetail").addEventListener("click", () => {
  $("#errDetail").classList.toggle("show");
});

/* ---------- 补来源 / 编辑来源 弹窗 ---------- */
const modal = $("#modal");

function syncModalType() {
  const radios = $$<HTMLInputElement>('input[name="stype"]');
  const idx = Math.max(0, radios.findIndex((r) => r.checked));
  $("#mPatternWrap").hidden = idx !== 3;
  $<HTMLInputElement>("#mInput").placeholder =
    idx === 0
      ? "owner/repo"
      : idx === 1
        ? "https://…/latest.yml"
        : idx === 2
          ? "https://…（官网链接）"
          : idx === 3
            ? "https://…（网页或下载直链）"
            : "https://…（安装包 exe 的下载直链）";
}
$$<HTMLInputElement>('input[name="stype"]').forEach((r) => r.addEventListener("change", syncModalType));

/** 从待补来源点「手动补」/「＋ 补一个来源」/「编辑」都走它：key 传了就是给这个软件补/改 */
function openModal(key?: string, prefill?: SourceDef) {
  const nameEl = $<HTMLInputElement>("#mName");
  const inputEl = $<HTMLInputElement>("#mInput");
  const patEl = $<HTMLInputElement>("#mPattern");
  const radios = $$<HTMLInputElement>('input[name="stype"]');

  nameEl.value = key ?? "";
  nameEl.readOnly = !!key;
  inputEl.value = "";
  patEl.value = "";

  let idx = 0;
  if (prefill) {
    if (prefill.type === "github") {
      idx = 0;
      inputEl.value = prefill.repo;
    } else if (prefill.type === "electron-feed") {
      idx = 1;
      inputEl.value = prefill.url;
    } else if (prefill.type === "web") {
      idx = 2;
      inputEl.value = prefill.url;
    } else if (prefill.type === "page") {
      idx = 3;
      inputEl.value = prefill.url;
      patEl.value = prefill.pattern ?? "";
    } else if (prefill.type === "exe") {
      idx = 4;
      inputEl.value = prefill.url;
    }
  }
  radios.forEach((r, i) => (r.checked = i === idx));
  syncModalType();

  modal.classList.add("show");
  (key ? inputEl : nameEl).focus();
}

$("#btnAdd").addEventListener("click", () => openModal());
$$("[data-addsrc]").forEach((b) => {
  b.addEventListener("click", () => openModal());
});
$("#modalClose").addEventListener("click", () => modal.classList.remove("show"));
$("#modalCancel").addEventListener("click", () => modal.classList.remove("show"));
modal.addEventListener("click", (e) => {
  if (e.target === modal) modal.classList.remove("show");
});

async function saveModal() {
  const key = $<HTMLInputElement>("#mName").value.trim();
  const val = $<HTMLInputElement>("#mInput").value.trim();
  const pat = $<HTMLInputElement>("#mPattern").value.trim();
  const radios = $$<HTMLInputElement>('input[name="stype"]');
  const idx = Math.max(0, radios.findIndex((r) => r.checked));
  if (!key) {
    toast("先把软件名写上");
    return;
  }
  if (!val) {
    toast("把仓库 / 链接填上");
    return;
  }

  const url = val.startsWith("http") ? val : "https://" + val;
  let def: SourceDef;
  if (idx === 0) {
    // GitHub：允许直接贴 https://github.com/owner/repo 的链接
    const repo = val.replace(/^https?:\/\/(www\.)?github\.com\//i, "").split(/[/?#]/).slice(0, 2).join("/");
    def = { type: "github", repo };
  } else if (idx === 1) {
    def = { type: "electron-feed", url };
  } else if (idx === 2) {
    def = { type: "web", url };
  } else if (idx === 3) {
    def = pat ? { type: "page", url, pattern: pat } : { type: "page", url };
  } else {
    def = { type: "exe", url };
  }

  try {
    await invoke("add_source", { key, def });
    modal.classList.remove("show");
    toast(`已写入 sources.json：${key}，重新检查中…`);
    await refresh();
  } catch (e) {
    toast("写入 sources.json 失败：" + String(e));
  }
}

$("#mSave").addEventListener("click", () => void saveModal());

/* ---------- 设置（settings.json 真落盘） ---------- */
let settings: Settings = {
  autoCheck: true,
  includePrerelease: false,
  githubToken: "",
  silentUpgrade: true,
  notify: true,
  scheduleOn: false,
  scheduleFreq: "daily",
  scheduleDay: "",
  scheduleTime: "09:00",
};

/** 定时检查的「周几 / 几号」下拉跟着频率走 */
function syncScheduleUI() {
  const freq = settings.scheduleFreq || "daily";
  $<HTMLSelectElement>("#setSchedFreq").value = freq;
  $<HTMLSelectElement>("#setSchedWeek").hidden = freq !== "weekly";
  $<HTMLSelectElement>("#setSchedMonth").hidden = freq !== "monthly";
  if (freq === "weekly") {
    $<HTMLSelectElement>("#setSchedWeek").value = settings.scheduleDay || "MON";
  } else if (freq === "monthly") {
    $<HTMLSelectElement>("#setSchedMonth").value = settings.scheduleDay || "15";
  }
  $<HTMLInputElement>("#setSchedTime").value = settings.scheduleTime || "09:00";
}

function applySettingsUI() {
  $<HTMLInputElement>("#setAutoCheck").checked = settings.autoCheck;
  $<HTMLInputElement>("#setPre").checked = settings.includePrerelease;
  $<HTMLInputElement>("#setSilent").checked = settings.silentUpgrade;
  $<HTMLInputElement>("#setToken").value = settings.githubToken;
  $<HTMLInputElement>("#setNotify").checked = settings.notify;
  $<HTMLInputElement>("#setSchedOn").checked = settings.scheduleOn;
  syncScheduleUI();
}

async function loadSettings() {
  if (!isTauri) return;
  try {
    settings = await invoke<Settings>("get_settings");
  } catch {
    /* 读不到就用默认值 */
  }
  applySettingsUI();
}

async function saveSettings() {
  if (!isTauri) return;
  try {
    await invoke("save_settings", { s: settings });
  } catch (e) {
    toast("保存设置失败：" + String(e));
  }
}

async function exportSources() {
  try {
    const p = await invoke<string>("export_sources");
    toast(`已备份：${p}`);
    void invoke("reveal", { path: p });
  } catch (e) {
    toast("备份失败：" + String(e));
  }
}

if (isTauri) {
  $("#setAutoCheck").addEventListener("change", async (e) => {
    settings.autoCheck = (e.target as HTMLInputElement).checked;
    await saveSettings();
    toast(settings.autoCheck ? "已开启：启动时自动检查" : "已关闭：启动时自动检查");
  });
  $("#setPre").addEventListener("change", async (e) => {
    settings.includePrerelease = (e.target as HTMLInputElement).checked;
    await saveSettings();
    toast(`已保存：预发布版本${settings.includePrerelease ? "算" : "不算"}「有新版本」（下次检查生效）`);
  });
  $("#setSilent").addEventListener("change", async (e) => {
    settings.silentUpgrade = (e.target as HTMLInputElement).checked;
    await saveSettings();
    toast(`已保存：静默升级 ${settings.silentUpgrade ? "开" : "关"}`);
  });
  $("#btnSaveToken").addEventListener("click", async () => {
    settings.githubToken = $<HTMLInputElement>("#setToken").value.trim();
    await saveSettings();
    toast(settings.githubToken ? "Token 已保存（只存在本机 settings.json）" : "Token 已清空");
  });

  // 定时检查：开关 / 频率 / 周几 / 几号 / 时间 —— 改完就同步 Windows 任务计划
  const applyScheduleNow = async (on: boolean) => {
    try {
      const desc = await invoke<string>("apply_schedule");
      toast(on ? `已登记 Windows 任务计划：${desc}` : "已关闭定时检查（任务计划已删）");
    } catch (e) {
      toast("设置定时检查失败：" + String(e));
      if (on) {
        // 没登记成功（比如 UAC 被取消了）→ 开关拨回去，别让界面骗人
        settings.scheduleOn = false;
        $<HTMLInputElement>("#setSchedOn").checked = false;
        await saveSettings();
      }
    }
  };
  const onScheduleEdited = async () => {
    await saveSettings();
    if (settings.scheduleOn) await applyScheduleNow(true);
  };

  $("#setSchedOn").addEventListener("change", async (e) => {
    settings.scheduleOn = (e.target as HTMLInputElement).checked;
    await saveSettings();
    await applyScheduleNow(settings.scheduleOn);
  });
  $("#setSchedFreq").addEventListener("change", async (e) => {
    settings.scheduleFreq = (e.target as HTMLSelectElement).value;
    const d = settings.scheduleDay;
    if (settings.scheduleFreq === "weekly" && !["MON", "TUE", "WED", "THU", "FRI", "SAT", "SUN"].includes(d)) {
      settings.scheduleDay = "MON";
    }
    if (settings.scheduleFreq === "monthly" && !/^([1-9]|1\d|2[0-8])$/.test(d)) {
      settings.scheduleDay = "15";
    }
    syncScheduleUI();
    await onScheduleEdited();
  });
  $("#setSchedWeek").addEventListener("change", async (e) => {
    settings.scheduleDay = (e.target as HTMLSelectElement).value;
    await onScheduleEdited();
  });
  $("#setSchedMonth").addEventListener("change", async (e) => {
    settings.scheduleDay = (e.target as HTMLSelectElement).value;
    await onScheduleEdited();
  });
  $("#setSchedTime").addEventListener("change", async (e) => {
    settings.scheduleTime = (e.target as HTMLInputElement).value || "09:00";
    await onScheduleEdited();
  });
  $("#setNotify").addEventListener("change", async (e) => {
    settings.notify = (e.target as HTMLInputElement).checked;
    await saveSettings();
    toast(settings.notify ? "已开启：发现新版本时弹系统通知" : "已关闭：系统通知");
  });

  $("#btnOpenData").addEventListener("click", () => void invoke("open_data_dir"));
  $("#btnBackup").addEventListener("click", () => void exportSources());

  // 来源页：导入 / 导出
  $("#btnExport").addEventListener("click", () => void exportSources());
  $("#btnImport").addEventListener("click", () => $<HTMLInputElement>("#srcFile").click());
  $<HTMLInputElement>("#srcFile").addEventListener("change", async (e) => {
    const input = e.target as HTMLInputElement;
    const f = input.files?.[0];
    if (!f) return;
    try {
      const text = await f.text();
      const n = await invoke<number>("import_sources", { text });
      input.value = "";
      toast(`已导入 ${n} 条来源（同名的已覆盖），重新检查中…`);
      await refresh();
    } catch (err) {
      input.value = "";
      toast("导入失败：" + String(err));
    }
  });
}

/* ---------- 启动 ---------- */
async function boot() {
  await loadSettings();

  // 先显示上一次的检查结果（定时检查 --check 跑完会写 last_scan.json），不用干等
  if (isTauri) {
    try {
      const c = await invoke<{ at: string; scan: ScanResult } | null>("get_last_scan");
      if (c && c.scan) {
        scan = c.scan;
        lastChecked = c.at;
        renderAll();
        setState("idle");
        $("#aLast").textContent = `上次检查 ${c.at}`;
      }
    } catch {
      /* 没缓存就算了 */
    }
  }

  if (settings.autoCheck) {
    void refresh();
  } else if (!scan) {
    setState("idle");
    $("#aLast").textContent = "自动检查已关，点「检查更新」开始";
  }
}

void boot();