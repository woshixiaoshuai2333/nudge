# 催更 · Nudge

> winget 漏掉的，我来催。

给 winget 补漏的 Windows 软件更新面板：**winget 管得了的要管，管不了的更要管。**

- winget 能识别的应用 → 交给 winget 查更新、一键升级；
- winget 名录里没有的「盲区」（GitHub Releases / Electron 更新清单 / 官网链接）→ 用一份你自己维护的本地 `sources.json` 管。

## 下载安装

到 [Releases](https://github.com/woshixiaoshuai2333/nudge/releases) 下载 `Nudge_0.3.2_x64-setup.exe`（装完就是中文「催更」），双击安装即可（Windows 10/11 x64）。

- 数据与配置都在 `D:\催更\`（`sources.json` / `settings.json` / `ignore.json` / `downloads\`），卸载不会删它；
- 装完第一件事：去「设置 → 定时检查更新」打开开关（会弹一次 UAC），之后它自己会定时悄悄检查；

> 状态：**v0.3**。界面 + 真实扫描：`winget list` + 注册表卸载项 + `sources.json` 盲区检查；
> winget 包可一键静默升级（`winget upgrade --silent`）；盲区安装包可下载到 `D:\催更\downloads\`（窗口底部任务条：进度 / 速度 / 取消 / 断点续传）。
> 装了 Mister Download Manager 的机器自动走它的 CLI 多连接下载（`get` / 取消后 `resume` 续传），没装的走内置下载；
> 每条更新都能「忽略」——从列表消失，设置页「已忽略的更新」里可随时恢复提醒（存 `D:\催更\ignore.json`）。
> 待补来源：winget 没管、`sources.json` 也没覆盖的软件会自动找源——
> ① 注册表 `URLUpdateInfo`（GitHub 链接直认 / `.yml` 当 Electron 清单 / 其它当官网链接）→ ② 安装目录的 `resources\app-update.yml` → ③ GitHub 按名字搜（同名 + ≥10 星才算，标「猜的」）；
> 点「用这个来源」就写进 `sources.json`，没猜出来的点「忽略」眼不见为净。
> 设置页的开关真的落盘 `settings.json`：启动时自动检查 / 包含预发布版本 / GitHub Token（只发给 api.github.com）/ 静默升级；
> 来源页可 编辑 / 删 / 重查、导入 / 导出（带时间戳的备份）/ 备份 `sources.json`，数据目录一键打开；「添加来源」弹窗支持 普通网页 + 版本号正则。
> 安装包校验：下载完拿来源给的摘要对一遍——GitHub Releases 的 `digest`（SHA-256）或 Electron 清单的 `sha512`；
> 对不上会提示「校验不一致，建议重下」，没摘要的来源（官网直链）就明说「未校验」。
> 定时检查：设置页可选 **每天 / 每周 / 每月 + 时间**，登记一条 Windows 任务计划「Nudge 定时检查」；
> 到点以 `nudge.exe --check` 无窗口模式跑一遍（错过时点开机后补跑），结果存 `last_scan.json` —— 界面启动先显示上次结果，再后台复查。
> （登记/删除任务计划需要管理员权限，会弹一次 UAC 让用户点「是」。）
> 系统通知：**winget 可更新 + 盲区有新版本都报**，汇总成一条 Windows 通知；同一批版本只提醒一次（`notified.json`）；手动「检查更新」和定时检查共用同一套。
> 「已装软件」页：本机注册表扫到的全部软件和版本（winget 管的 + 自己装的）都能查，支持搜索；winget 升级失败会把错误码翻成人话；「怎么转 winget？」图文教程弹窗。

![更新页](docs/screenshot-v0.2.png)

![盲区清单](docs/screenshot-v0.2-blind.png)

![来源抽屉（真实附件 + 下载）](docs/screenshot-v0.2-drawer.png)

## 技术栈

| 层 | 选型 |
| --- | --- |
| 壳 | Tauri 2（Rust） |
| 前端 | Vite + TypeScript（原生 DOM，无框架） |
| 界面 | 02 原生亚克力：无边框 + 透明 + `windowEffects: acrylic` |
| 平台 | Windows 11 / WebView2 |

## 开发

```powershell
npm install
npm run tauri dev      # 开发（热更新）
npm run tauri build    # 打包
```

需要：Node 20+、Rust stable（`x86_64-pc-windows-msvc`）、MSVC 生成工具 + Windows SDK。

## 目录

```
nudge/
├─ index.html            # 窗口四页：更新 / 软件 / 来源 / 设置 + 抽屉 + 弹窗
├─ src/
│  ├─ main.ts            # 界面状态机与交互
│  └─ styles.css         # 02 亚克力样式
├─ docs/                 # 截图
└─ src-tauri/
   ├─ tauri.conf.json    # 窗口：1000×700、无边框、透明、acrylic
   ├─ capabilities/      # 窗口按钮 / 拖动所需权限
   └─ src/               # Rust 侧：扫描 / 检查 / 升级 / 下载 / 校验 / 定时检查 / 通知
```

## 数据从哪来

- **winget 可更新**：`winget list` 输出里 `Available` 列非空的行（Rust 侧按终端显示宽度切列，兼容中文名）
- **盲区**：`D:\催更\sources.json` 里你维护的条目，按名字匹配注册表 `DisplayVersion` 拿本地版本
  - `github` → `api.github.com/repos/{repo}/releases/latest`
  - `electron-feed` → 拉 `latest.yml` / `stable.yml`，读 `version:`
  - `page` → 抓普通网页（或跟下载跳转），从页面里的 `Version x.y.z` / 最终文件名里读版本号；可选 `pattern` 正则（第 1 个捕获组 = 版本号）
  - `winget-hint` → 只提示「建议转 winget」
  - `web` → 只放链接，点开自己看
  - `exe` → 把安装包下载到临时目录，读它 PE 版本资源里的 `ProductVersion` 当最新版（适合官网只给下载直链、页面里读不到版本号的驱动，比如狼途 L19）

## 把软件「交给 winget 管」

盲区里标着「建议转 winget」的软件，winget 仓库里已经有它的包了，只是你现在这份是官网装的、winget 不认。转过去只要 4 步（在 PowerShell / Windows 终端 里跑，不用管理员，winget 要提权时会自己弹 UAC）：

1. 卸掉现在这份：`winget uninstall <软件ID>`（例：`winget uninstall PixPin.PixPin`）；或者去「设置 → 应用」里手动卸；
2. 用 winget 装回来：`winget install --id <软件ID> -e --accept-package-agreements --accept-source-agreements`
3. 回催更点「检查更新」→ 它就从盲区消失，出现在「winget 可更新」列表里，以后一键升级；
4. 软件 ID 就写在盲区那条的右侧（比如 `PixPin.PixPin`）。不想转？点那行的「忽略」就行。

> 应用内：盲区标题栏的「怎么转 winget？」按钮 + 详情抽屉里的「怎么转？看教程」都能打开同一份图文步骤。

## 路线

- [x] v0.1 界面：02 原生亚克力窗口 + 8 个状态 + 来源页 + 设置页
- [x] v0.2 扫描：注册表卸载项 + `winget list` 解析 + `sources.json` 盲区检查（版本比较）
- [x] 一键升级：`winget upgrade --silent`（行内 / 批量）；盲区安装包下载到 `D:\催更\downloads\`（进度事件）
- [x] 忽略名单（永不提醒，设置页可恢复）＋ 底部下载任务条（进度 / 速度 / 取消 / 断点续传）
- [x] 下载联动 Mister Download Manager：检测到就用（仅此时显示「Mister 下载」），取消后 `resume` 续传；没有就内置下载
- [x] 盲区自动找源：注册表 `URLUpdateInfo` → Electron `app-update.yml` → GitHub 搜仓库；新增「待补来源」清单 + 「用这个来源」写回 `sources.json`
- [x] 设置页真正落盘（`settings.json`：启动自动检查 / 包含预发布 / GitHub Token / 静默升级）
- [x] 来源管理：编辑、删除、导入、导出（带时间戳备份）、打开数据目录；补来源弹窗支持「普通网页 + 版本号正则」
- [x] 安装包校验：GitHub `digest`（SHA-256）/ Electron 清单 `sha512`（base64→hex），下完自动比对；Electron 清单的 `path`/`size` 也补上了（DeepSeek 的安装包现在能直接下）
- [x] 定时检查：Windows 任务计划（每天 / 每周 / 每月 + 时间，需 UAC 一次）；`--check` 无窗口跑；`last_scan.json` 缓存；错过补跑
- [x] 系统通知：winget 可更新 + 盲区有新版本 汇总一条；同一批版本只提醒一次（`notified.json`）
- [x] `exe` 来源类型（下安装包读 `ProductVersion`）；winget 可更新行也带软件小图标；安装包 / 快捷方式改中文名「催更」
- [x] 「已装软件」页：浏览本机所有软件和版本（winget 管的 + 注册表里的都在，支持搜索）；winget 升级失败错误码翻译成人话；「怎么转 winget」图文教程弹窗

## 许可

MIT