<p align="center"><img src="crates/app/assets/icon/icon-512.png" width="120" alt="RustLeague"></p>

# RustLeague

> **非官方项目，与 Riot Games、腾讯没有任何关联，也没有得到它们的认可。** 不读写游戏内存、不注入、不改客户端文件、不碰游戏本体进程，但作为非官方第三方界面无法替官方打包票；使用第三方客户端存在风险，请自行评估并承担。

用 Rust 写的英雄联盟客户端界面（专注 Windows），替代官方界面进程。不含浏览器内核。不读写游戏内存、不注入、不改客户端文件、不做对局内功能，不自动选英雄、不自动点赞。

“自动接受对局”和“自动再来一局”是两个可选便利开关，默认都关，在大厅按需开启、风险自担；开了以后倒数时可以随时取消当次。

操作只发给本机客户端后台。选人数据和战绩另外读取几个网站：OP.GG（国际服）、掌盟（国服）和国服战绩服务。发给前两个的只有英雄、分路、段位；战绩服务用的是你登录客户端时已有的凭证。

当前版本 0.6.1：
- **修复云顶之弈建房“客户端没有接受”**：收紧云顶队列筛选（过滤 `isVisible == false` 及内部测试/教程/人机队列），跨峡谷与云顶/离开自定义/结算页建房前自动清理前置状态，并翻译常见 LCU 建房拒绝错误码为清晰中文提示。
- **社区高频功能与实机体验升级**：开黑「转移房主」、进房后常驻左侧模式边栏 1 键直切模式、模式选择页提亮高清原画大舞台、好友官方分组（自动清洗 `**Default` 为「默认分组」）/ 游戏中显示「模式 · 游戏时间」/ 同局同房徽标、大厅队内聊天、结算页互相点赞 / 收到点赞 / 赛后聊天 / 加好友 / 举报、战绩页对局回放下载与观看、一键全领与可选自动领奖、顶栏基础设置浮层 & 队内语音开关 & 顶栏三档彻底退出、WeGame 快捷直启 / TCLS 直启双入口（含 UAC 提权回退与开机自动拉起）、零依赖多路软混音引擎 + 大厅/排位可选 BGM + WASAPI `IAudioSessionNotification` 毫秒级静音原生客户端（含 `LeagueClient.exe`）、BP 符文全套悬停预览 / 已拥有皮肤筛选 / 分路常用英雄收藏，以及 Windows Scoop 包管理支持。

历史版本：0.6.0 方案 A+ 暗金精雕端游 UI 大升级并修复训练/自定义建房、结算回大厅、对局安全释放内存、切回官方多窗与云顶动态队列；0.5.5 移除大乱斗/海斗备战席 3 秒冷却并修正提示音；0.5.4 补齐弹窗压制、静音、防锁帧、云顶装扮与自动更新；0.5.3（已在国服真机验证）修了禁用时没有英雄可点、选人官方界面再次弹出与辅助分路显示；0.5.2 换上新图标；0.5.1 起窗口不在前台时不再被限到 30 帧；0.5.0 起接入选人推荐、对位出装、一键符文、队友战绩备注、战绩查询与自动接受/再来一局开关；0.4.0 重做选人与海斗；0.3.x 补齐聊天与商城预读。实测步骤见 [docs/windows-test.md](docs/windows-test.md)。

![大厅](docs/screenshots/lobby.jpg)

![选人页与皮肤托盘](docs/screenshots/final.jpg)

![云顶之弈装扮切换](docs/screenshots/tft.jpg)

- 能做什么、哪些必须实测：[docs/feasibility.md](docs/feasibility.md)
- 视觉规范：[docs/design.md](docs/design.md)
- 截图：[docs/screenshots](docs/screenshots)，其中 compare 是新旧并排，before 是 0.2.1 的原图，directions 是设计时的两个方向

## Windows 安装（Scoop）

```sh
scoop bucket add rustleague https://github.com/aredddd/RustLeague
scoop install rustleague/rustleague
```

## Windows 启动方式（免 WeGame 说明）

RustLeague 本身**不依赖 WeGame**，也不修改任何客户端文件，只要本机官方后台进程（`LeagueClient.exe`）登录运行即可接管：

- **国服**：等待页自动探测本机 WeGame 与 `TCLS\Client.exe`，提供「WeGame 快捷直启（免输密码）」与「TCLS 直启（免 WeGame，遇提权要求自动走标准 UAC）」双入口并记住偏好；还可在等待页或顶栏设置中按需开启「打开时自动拉起客户端」，接管成功后自动温和最小化 WeGame 主窗口。
- **外服**：直接通过 Riot Client（`RiotClientServices.exe`）启动并登录即可；等待页同样会自动识别外服安装清单并提供「启动外服客户端」入口。

## 在 Mac 上配模拟后台运行

开两个终端，都在仓库根目录。Rust 装在用户目录，没有改 PATH，所以先加载一次环境。

```sh
source ~/.cargo/env
cargo run -p mock-lcu -- --dir mock-run
```

```sh
source ~/.cargo/env
cargo run -p app --bin RustLeague -- --mock mock-run
```

界面打开后可以自己点着走完一局：开始匹配、接受、选人、对局、结算。默认第一次选人会有人秒退，用来演示退回排队。进出房间故意慢 1.2 秒，方便看过渡动画。战利品、任务、商城里的操作都只改模拟数据。

模拟后台第一次运行会从 Riot 公开的 Data Dragon 下载图标，存在 ~/Library/Caches/RustLeague-preview（以前下载过的话沿用旧目录 lol-client-preview），不进仓库也不进程序，可以随时删。没网或加 --offline 时用几何占位图。段位徽章、模式图、宝箱等 Data Dragon 没有的，从公开镜像 CommunityDragon 取。

想直接跳到某一屏，在模拟后台的终端里输入下面的词再回车：queue、ready、planning、ban、pick、wait、final、eog、penalty，以及大乱斗的 cards、bench、swap（有人请求换英雄）、nocards（读不到卡片）、odd（不认识的选人动作）、game（对局中）。另外 restart 模拟后台重启换端口，ux 模拟官方界面弹回，quit 退出。

## 重新生成截图

```sh
cargo run -p app --features shots --bin shots -- /tmp/shots
SHOT_SIZE=1240x760 cargo run -p app --features shots --bin shots -- /tmp/small ban history
```

docs/screenshots 里的是压成 JPG 的同一套图，图中的英雄原画、图标等美术素材归 Riot Games 所有。

## 检查

```sh
cargo test --workspace --features app/shots
cargo clippy --workspace --all-targets --features app/shots -- -D warnings
cargo fmt --all --check
```

## 在 Mac 上编 Windows 版

需要 cargo-xwin，以及 Homebrew 的 llvm 和 lld。

```sh
export PATH="/opt/homebrew/opt/llvm/bin:/opt/homebrew/opt/lld/bin:$PATH"
cargo xwin build --release -p app --bin RustLeague --target x86_64-pc-windows-msvc -j4
```

对外发布的包一律用脚本出，不要直接发上面编出来的文件，那里面带着本机路径和用户名：

```sh
tools/release/build.sh
```

它把路径换成中性的再编，编完检查一遍，生成 dist 里的 RustLeague-版本-release.exe 和附带许可文件的 RustLeague-版本.zip。

## 代码结构

| 目录 | 内容 |
| --- | --- |
| crates/lcu | 找到后台、HTTPS 与 WebSocket 连接、数据类型 |
| crates/flow | 状态机：阶段、选人、确认单、关闭官方界面的防循环、一次性操作 |
| crates/app | 界面、托盘、看门狗、诊断日志 |
| crates/insights | 数据层：推荐选人、出装符文、战绩、组队、海斗数据、备注、自动接受。见 docs/insights.md |
| crates/mock-lcu | 模拟后台，真实的 HTTPS 与 WebSocket，自签证书 |
| tools/compare | 在 Windows 上对比官方客户端和 RustLeague 的占用与流畅度，见里面的 README |
| tools/icon | 改了图标的 SVG 以后，用 cargo run -p icon 重新生成 ico 和 PNG |
| tools/release | 出对外发布的包 |
| vendor/gpui_renderer_d3d11 | 图形库补丁，改为启动时编译着色器，因为 Mac 上没有微软的编译器 |

锁定、禁用、接受对局，以及开箱、合成、分解、重铸、购买、领取，都只发送一次。没收到回复时先查后台状态再告诉你结果，不会自动重发。

## 性能

Mac（Apple M3 Pro）发布构建，配模拟数据实测。测量时屏幕锁着，窗口没有真正显示，所以动画期间的占用和帧率没有有效数据，亮屏时内存也可能更高。这些不是 Windows 上的结果。下表是第一版的数据。**0.3.0 重测过大厅空闲：80 MB，15 秒里用了 0.02 秒 CPU，约 0.1%。** 比 0.2.0 的 51 MB 多，因为背景换成了整幅原画。选人和结算在锁屏下没有真正画出来，没有有效的内存数据。

| 项目 | 数值 |
| --- | --- |
| 启动到窗口打开 | 0.36 秒 |
| 大厅空闲 | 49 MB，CPU 0.00% |
| 选人倒计时中 | 49 MB，CPU 0.16% |
| 对局中（窗口已关，留在托盘） | 49 MB，CPU 0.00% |
| 结算 | 80 MB，CPU 0.00% |

真实窗口的出帧用 tools/pace 测，结果见 docs/report-0.5.1.md。选人的逐帧耗时另用 jank 测量，结果见 docs/report.md，口径见 docs/report-0.3.1.md：

```sh
cargo run --release -p app --features shots --bin jank
```

## 诊断日志

Windows 上在 %LOCALAPPDATA%\RustLeague\log.txt，上一次的是同目录 log.old.txt。旧目录 qingduan 里的设置第一次启动时会带过来，旧目录不删。记阶段变化、接口路径和结果、官方界面的出现与关闭、队列和模式、选人数据的字段名和类型、慢帧，以及后台拒绝操作时的原文（先抹掉请求里带的文字、名字和编号）。不记端口、密码、聊天内容、召唤师名和玩家编号。

同目录还有三样只留在本机的东西：insights 是数据缓存，notes.json 是你写的玩家备注（含对方的编号和名字），auto.json 是两个开关的状态。发日志时不要把 notes.json 一起发。

## 许可

代码按 [MIT](LICENSE) 授权。Riot Games 的原画、图标等素材不在授权范围内。第三方代码和字体按 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 和它们各自的许可证。
