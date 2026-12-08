# Game Daily Hub

使用 **Tauri 2、React、TypeScript 和 Rust** 的 Windows 游戏账号管理桌面端。

## 原型功能

- **账号总览**支持米游社扫码登录，读取绑定的原神和崩铁国服角色及实时便笺。账号卡片显示体力、派遣、洞天宝钱或储备开拓力等数据。点卡片内的「刷新」可单独更新角色，也可以点「刷新全部」。刷新失败时保留上次读到的便笺。
- **卡片管理**支持备注、关注和单独隐藏账号。点击「调整顺序」后可拖动卡片或用上下箭头移动。通过「仅看隐藏」可找回并恢复卡片。卡片设置保存在本机。
- **战绩**从已连接米游社的账号卡片按需查询。原神显示幻想真境剧诗与幽境危战，崩铁显示异相仲裁。打开期次可查看相应的幕数、星数、难度或用时。
- **角色**从已连接米游社的原神和崩铁账号卡片打开，复用扫码会话读取已拥有角色。点「刷新角色」只更新当前账号。原神显示等级、命座、武器、圣遗物和天赋，崩铁显示等级和星魂，选中角色后读取光锥与行迹。
- **手动账号**支持原神、崩铁、明日方舟和重返未来：1999，可填写体力并编辑本地卡片。
- **抽卡记录**支持导入原神 UIGF v3、原神／崩铁 UIGF v4 和崩铁 SRGF v1 的 JSON 文件。记录归入 SQLite，按游戏、UID 和记录 ID 合并，可按卡池筛选，也可从账号卡片直接打开对应 UID 的档案。
- **游戏记账本**支持按游戏登记、编辑和删除人民币支出，可筛选游戏并按日或按月汇总。点击汇总区间可查看对应明细。
- **同步祈愿**从已扫码的原神国服账号读取角色、武器、集录、常驻和新手祈愿。打开卡片的「祈愿记录」后点「同步祈愿」，当前可查记录会合并到该 UID 的本地档案。
- **同步跃迁**支持 Windows 崩铁国服客户端。打开游戏里的「跃迁 → 历史记录」并等首页加载，再从账号卡片进入「跃迁记录」，点击「同步跃迁」。程序会自动分页查询，按 UID 与记录 ID 合并到本地档案。
- **MuMu 实例**通过 Windows 安装信息发现管理程序，显示实例状态和 ADB 地址。点某一行的「启动」即可启动该实例，页面会在 Android 就绪后更新状态。已识别的实例进程退出时，设备页会自动更新对应状态。
- **游戏与辅助工具**在「设备与工具」页启动原神、崩铁 PC 客户端或本机的 MAA、M9A。两款游戏优先从米哈游启动器的安装记录检测，更新仍通过原有启动器进行。辅助工具从桌面或开始菜单快捷方式查找，并按自身配置运行。
- **PC 版本检测**显示原神、崩铁的本地版本。对于已登记在 HoYoPlay 的国服和国际服安装，进入「设备与工具」或点击「自动检测」时查询正式更新和预下载。任一可用时可打开关联的官方启动器。
- **手动添加启动路径**在「设备与工具」页选择对应的游戏或工具 EXE，路径只保存在本机，可随时更换或恢复自动检测。MuMu 手动选择的是 `MuMuManager.exe`，随后读取该管理程序的实例列表。
- **到期提醒**显示原神、崩铁、重返未来：1999 和明日方舟国服已收录活动和卡池的截止时间。应用内会提醒 24 小时内到期的条目，启动时及运行期间每四小时刷新，也可手动刷新。来源为 [SRA 活动日历](https://starrailassistant.top/reference/public-api/)、[UIGF 祈愿数据](https://github.com/UIGF-org/CurrentBannerWatcher)、崩铁游戏公告、[TapTap 官方公告](https://www.taptap.cn/app/221062/topic?type=official)和[方舟国服游戏数据镜像](https://github.com/Kengxxiao/ArknightsGameData)。1999 按公告正文中可识别的时间收录。
- **下一版本倒计时**原神和崩铁按 SRA 的版本日程显示预计换版时间，重返未来：1999 和明日方舟在官方发布下一次大版本维护日期后显示维护开始时间。
- **活动月历**在「到期提醒」内切换查看。按北京时间显示已收录的活动和卡池，支持翻月、回到今天及按游戏或类型筛选。选中日期可查看条目的开始和截止时间。

在「添加账号 → 米游社扫码」生成二维码，用米游社 App 扫码并在手机上确认。扫码会话可以读取米游社小组件的体力数据。同一游戏绑定多个角色时，程序按各角色的 UID 和区服请求便笺。若米游社要求安全验证或启用实时便笺，按官方 App 中的提示处理后再刷新。连接窗口也支持导入已有 Cookie，并选填同一会话的设备 ID 和设备指纹。

账号、抽卡、游戏支出和手动启动路径统一存放在应用数据目录的 `game-daily-hub.sqlite3`。首次打开数据库时，一次性导入同目录下存在的 `accounts.json`、`gacha.json` 和 `launchers.json`，原文件保留为备份。米游社凭据通过 Windows DPAPI 加密。国服接口参考 [genshin.py](https://github.com/seriaati/genshin.py) 和 [AUTO-MAS 的扫码协议实现](https://github.com/AUTO-MAS-Project/AUTO-MAS/blob/18567cf1234ee1de9e0b83b8b677f27e423e7d2d/app/tools/miyoushe_qr.py)。

## 本地运行

需要 Node.js 22、Windows x64 MSVC Rust 工具链、Visual Studio C++ 构建工具、Windows SDK 和 WebView2。

```powershell
npm ci
npm run tauri dev
```

在 Windows 本机编译可直接运行的程序。

```powershell
npm run tauri build
```

可执行文件位于项目的 `src-tauri/target/release/game-daily-hub.exe`。可用 `GAME_DAILY_HUB_DATA_DIR` 指定独立的数据目录。启动路径也支持每个工具的环境变量 `GAME_DAILY_HUB_MUMU_MANAGER`、`GAME_DAILY_HUB_MAA_EXE`、`GAME_DAILY_HUB_M9A_EXE`、`GAME_DAILY_HUB_GENSHIN_EXE` 和 `GAME_DAILY_HUB_STARRAIL_EXE`。应用内手动选择的路径优先使用。

## 目标

- 按账号展示体力、预计回满时间、每日待办和最近运行结果。
- 发现 MuMu 安装及实例，将工具、账号与设备明确关联。
- 通过独立适配器连接现有 MAA / M9A，保留用户原有配置。
- 扩展游戏数据源和可同步的状态字段。
- 记录任务运行、失败原因和需要人工处理的情况。

## 文档

- [探索报告](docs/research.md)：现有项目、代码证据、验证范围和未决问题。
- [架构草案](docs/architecture.md)：数据模型、适配器与任务状态。
- [实施路线](docs/roadmap.md)：阶段目标和验收条件。
- [配置示例](examples/workspace.example.json)：不含凭据的占位数据。

## 运行本机探测

需要 PowerShell 7.2 或更新版本。默认只检查注册表安装项、快捷方式目标及文件版本，不读取浏览器 Cookie、游戏账号凭据或工具的任务配置。

```powershell
pwsh -NoProfile -File scripts/Probe-Environment.ps1
```

显式查询 MuMu 已有实例：

```powershell
pwsh -NoProfile -File scripts/Probe-Environment.ps1 -QueryMumu
```

也可以提供 `-MumuManagerPath`，或用 `-GameRoots` 指定需要检查的游戏目录。实例查询只执行 `info -v all`，不会启动模拟器或游戏；查询程序可能写入自身运行日志。部分环境需要在沙箱外运行，失败会记录为未验证。

默认报告保存在被 Git 忽略的 `.local/environment.json`。报告可能包含本机路径、模拟器名称和 ADB 地址，请在分享前脱敏。

## 检查仓库

安装前端依赖后运行本地检查。

```powershell
npm run check
```

项目使用本地检查，不配置 GitHub Actions。

## 参与和开源范围

欢迎围绕已列出的验证项提交 issue。报告问题时请使用脱敏配置，不要上传 Cookie、Token、账号数据库或完整本机探测报告。

本仓库原创内容采用 MIT 协议。第三方依赖与参考项目保留各自许可。
