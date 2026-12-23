# 不接真实客户端，能做到什么程度

调研日期：2026-12-22。结论先行：

1. **能做。** 选人、排队、接受对局、好友、战绩、结算用到的接口全部有公开来源，且同类工具已在用其中大部分。
2. **在 Mac 上能验证的是“逻辑对不对、好不好看、快不快”**，不能验证“国服真实后台是不是这样回应”。模拟后台是我们按文档写的，它通过只说明程序和文档一致。
3. **最大的未知**都只能在国服真机上看：官方界面被拉起的时机是否和国际服一样；没有官方界面时能不能正常进游戏和走完结算；国服的反作弊与运营规则对这种用法的态度。
4. **没有找到现成的完整原生替代客户端。** 能找到的都是“关掉界面省内存”或“另一个窗口辅助选人”。

文中标记：【有来源】来自源码或文档；【推测】没有找到来源，只能实测。

## 整体流程

```mermaid
flowchart LR
  A[WeGame 启动并登录] --> B[后台 LeagueClient<br/>官方界面 LeagueClientUx]
  B --> C[RustLeague读官方界面的命令行<br/>拿到端口和密码，只放内存]
  C --> D[连上后台并读到召唤师<br/>说明登录完成]
  D --> E[在大厅里请求后台关闭官方界面]
  E --> F[排队 / 就位确认 / 选人<br/>后台会重新拉起官方界面<br/>弹出来就收起，有次数上限]
  F --> G[后台拉起游戏<br/>RustLeague关窗、释放图片]
  G --> H[结算 / 再来一局]
  H --> E
  F -. 点“切回官方界面”或RustLeague退出 .-> B
```

## 逐项功能

“模拟可验证”指程序逻辑，不代表真实后台一定如此。

### 接管官方界面

| 功能 | 接口或手段 | 接口是否已知 | 模拟能验证 | 必须实测 |
| --- | --- | --- | --- | --- |
| 取得端口、密码 | 官方界面进程命令行里的 app-port、remoting-auth-token、app-pid | 已知【有来源：LeagueAkari】 | 解析、引号、缺字段 | WeGame 以管理员启动时，普通权限能否读到 |
| 备选：lockfile | LeagueClient 目录下的 lockfile | 国际服已知；**国服是否存在是【推测】** | 解析、进程号核对 | 国服是否有这个文件 |
| 关闭官方界面 | POST /riotclient/kill-ux | 已知【有来源：LeagueAkari、League-Unglitch】 | 是 | 国服是否同样有效 |
| 收起、放出官方界面 | POST /riotclient/ux-minimize、ux-show | 已知【有来源：接口文档；dosxnjos/lol-client 真机用过收起】 | 是 | 国服是否有效 |
| 恢复官方界面 | POST /riotclient/launch-ux | 已知【有来源，同上】 | 是 | 恢复耗时，League-Unglitch 写 5 到 10 秒 |
| 官方界面自己弹回 | 轮询进程和窗口状态；后台会推送 /riotclient/ux-state/request | 国际服已证实，见下一节 | 停手策略，见下一节 | 国服时机是否相同 |
| 后台重启换端口 | 重新读命令行 | 已知 | 是（模拟端口、密码、进程号全变） | 后台重启时是否会自己带起界面 |
| 关掉界面后读不到命令行 | 用内存里上次的凭证 | 已知【LeagueAkari 同样缓存】 | 是 | 无 |

#### 谁把官方界面拉起来（0.2.1 查清）

是客户端后台 LeagueClient 自己。依据是 [easylobby](https://github.com/rmuratah/easylobby) 在国际服 16.22 真机上的日志和问题记录（#177、#188、#342、#448），以及 dosxnjos/lol-client 的真机记录。【有来源，国际服】

| 时刻 | 后台做什么 |
| --- | --- |
| 找到对局、接受对局 | 进程没了就重新启动，还在就提到前台 |
| 进入选人 | 同上 |
| 最后调整结束前约 10 秒 | 要求主窗口露面 |
| 游戏关闭后约 1.5 秒 | 重新启动 |

**选人末尾到游戏启动之间关掉官方界面，会被当成秒退。** 同一来源在 2400 和 3270 队列都遇到过。League-Unglitch 说选人中重启界面不算秒退，两者说法不完全一致，按更危险的那个处理。国服 16.17 的 HITZY2002/lol-presence 也只在大厅里关。

所以 0.2.1 的规则是：

| 阶段 | RustLeague做什么 |
| --- | --- |
| 大厅 | 稳定 3 秒后关一次；又回来，隔 30 秒再关一次；还回来就停手并提示 |
| 排队、就位确认、选人、结算 | 绝不关闭。每次露面都收起（0.5.3 起，之前每个环节只收一次）。一个环节最多 6 次；10 秒内收了 3 次，或连续 2 次没效果，就停手 |
| 最后调整、进游戏 | 完全不碰 |
| 用户点了“切回官方界面” | 不碰，也不抢前台 |

#### 不让官方界面起来的几种做法（0.5.3 评估）

| 做法 | 结论 |
| --- | --- |
| 露面后只收起窗口（ux-minimize） | **采用。** 进程还在，后台看不出异常，不会被当成退出 |
| 选人里再关一次（kill-ux） | 不做。后台会重新拉起，选人末尾关掉在国际服真机上被当成秒退 |
| 占位进程 | 不做。后台按路径启动并跟踪它自己的子进程，外面有个同名进程拦不住它。真要拦，得替换或改名客户端文件，或者用注册表劫持启动，都越界；同名假进程还可能引起反作弊注意，也会干扰RustLeague自己找官方界面 |
| 挂起官方界面进程 | 只评估，没有做。要对别的进程动手，有反作弊风险；后台会等界面回应；需要切回官方界面时也不能马上用 |

#### 可禁用英雄清单

/lol-champ-select/v1/bannable-champion-ids 在点下第一个英雄之前可能只返回 [-1]（空禁）。【有来源：sunerpy/winer 在自定义征召真机上每 0.3 秒读一次的记录，4 次选人都是这样】对禁用动作提交一次英雄后，完整清单马上就来。**国服排位是否相同是【推测】。** 所以没有清单时，RustLeague用全部英雄顶替，去掉已被禁的，并每秒重取。

代价：每局开始时后台仍会把它启动一次，这一下的卡顿RustLeague拦不住。托盘里的“只收起不关闭”可以避开，但要多占内存，有人在国服 16.17 测得界面全开时共 912 MB，关掉后 286 MB。

### 大厅与排位

| 功能 | 接口 | 已知 | 模拟能验证 | 必须实测 |
| --- | --- | --- | --- | --- |
| 模式列表 | /lol-game-queues/v1/queues | 是 | 是 | 国服返回的模式名称与可见性 |
| 建房、离开 | /lol-lobby/v2/lobby | 是 | 是 | 无特殊 |
| 自定义房间 | 同上，customGameLobby | 是 | 是 | 征召模式一个人能否进选人 |
| 选位置 | …/localMember/position-preferences | 是 | 是 | 国服是否强制选两个位置 |
| 开始、取消匹配 | …/matchmaking/search | 是 | 是 | 无特殊 |
| 接受、拒绝 | /lol-matchmaking/v1/ready-check | 是 | 是，含“发出去但没收到回复” | 没有官方界面时确认是否照常计时（进度条按 12 秒画，是【推测】） |
| 排队惩罚 | search 里的 errors 与 lowPriorityData | 是 | 是 | 国服错误代码的取值 |

### 选人

| 功能 | 接口 | 已知 | 模拟能验证 | 必须实测 |
| --- | --- | --- | --- | --- |
| 整体状态 | /lol-champ-select/v1/session | 是 | 是，含秒退回到排队 | 队友名字被隐藏时的字段 |
| 预选、禁用、锁定 | …/session/actions/{id} | 是 | 是 | 无特殊 |
| 换楼层 | …/pick-order-swaps/{id}/{动作} | 是【有来源：KebsCS 2026-10 文档】；LeagueAkari 里另有 swaps 路径但从未调用 | 是 | **路径是否正确** |
| 换位置、换英雄 | position-swaps、champion-swaps | 是【同上】 | 是 | 路径是否正确 |
| 召唤师技能、皮肤 | …/session/my-selection | 是 | 是 | 炫彩的缩略图路径 |
| 符文页 | /lol-perks/v1/pages、currentpage | 是 | 是，含非法组合拦截 | 页数上限时的报错 |
| 队内聊天 | /lol-chat/v1/conversations | 是 | 是 | 国服是否过滤或延迟 |
| 退出选人 | 走登录会话代理的 quitV2 | 是【LeagueAkari】 | 是 | 国服是否仍有效；**会吃惩罚，放最后测** |

#### 大乱斗与海克斯大乱斗（0.2.1 新增）

依据：easylobby 仓库里 16.22 真机录像（3270 队列，自定义大乱斗）、league-remote 的抓包，以及 LeagueAkari 把 ARAM 和 KIWI 按同一套处理的代码。**2400 队列五人局在国服的数据没有找到录像，按同一机制处理是【推测】。**

| 环节 | 数据或接口 | 依据 |
| --- | --- | --- |
| 判断是不是发卡片 | 选人会话里 allowSubsetChampionPicks 为真 | 录像 |
| 发到手的卡片 | GET /lol-lobby-team-builder/champ-select/v1/subset-champion-list，返回两三个英雄编号 | 录像。会话里没有；推送约 12 秒后才来，所以进选人就主动读 |
| 选定 | PATCH …/session/actions/{id}，completed 为真 | 录像 |
| 备战席 | 会话里的 benchChampions；换：POST …/session/bench/swap/{英雄} | 录像、LeagueAkari |
| 什么时候能换 | 选卡片阶段只能换自己那几张，最后调整阶段都能换 | LeagueAkari 代码 |
| 重随 | POST …/session/my-selection/reroll，剩余次数在 rerollsRemaining | 录像里次数是 0，所以平时不显示按钮 |

没查到：连续换备战席的冷却时间；不选卡片时到点会怎样。遇到不认识的选人动作，或 4 秒后仍缺卡片、缺可选英雄，界面会给出说明和“切回官方界面”大按钮。

可选英雄清单在大乱斗里照样有一百七十个左右，第一版和 0.2.0 因此显示了普通的英雄格子，点了也没用，这就是“没有卡片”的原因。

### 好友、战绩、对局前后

| 功能 | 接口 | 已知 | 模拟能验证 | 必须实测 |
| --- | --- | --- | --- | --- |
| 好友、在线状态 | /lol-chat/v1/friends | 是 | 是 | 状态字段取值 |
| 私聊 | /lol-chat/v1/conversations/{好友编号}/messages | 是 | 是 | 没有历史会话时能否直接发 |
| 组队邀请 | invitations、received-invitations | 是 | 是 | 无特殊 |
| 战绩 | /lol-match-history/v1/… | 是，LeagueAkari 带国服真实样本 | 是 | 读取速度 |
| 段位与胜点变化 | /lol-ranked/v1/… | 是 | 是 | 胜点推送的时机 |
| 游戏启动 | 后台自己拉起 | 是 | 阶段切换、关窗、释放图片 | **没有官方界面时游戏窗口能否自动到最前面** |
| 点赞后进结算 | /lol-pre-end-of-game/v1/complete/{步骤} | 是【有来源：接口文档】 | 是 | **没有官方界面时是否会卡在点赞** |
| 结算 | /lol-end-of-game/v1/eog-stats-block | 是 | 是 | 国服字段是否一致 |


### 画面用到的美术（0.3.0 新增）

全部是读请求，读不到就用自己画的占位，不影响操作。

| 用途 | 来源 | 依据 | 必须实测 |
| --- | --- | --- | --- |
| 大厅背景 | GET /lol-summoner/v1/current-summoner/summoner-profile 里的 backgroundSkinId | 公开接口文档 | 国服是否返回 |
| 英雄与皮肤原画 | 英雄详情里的 splashPath | 接口数据自带的路径 | 图片大小和读取速度 |
| 段位徽章、模式图、模式图标、地图 | /lol-game-data/assets/ 下的固定路径 | CommunityDragon 镜像（2026-12-22 核对） | **国服同一路径有没有这些图** |

徽章和模式图是镜像里找到的固定路径，不是接口返回的，版本更新后可能变。流光翡翠在镜像同一目录里没有对应徽章，所以自己画了盾形。

### 战利品、任务、商城（0.2.0 新增）

| 功能 | 接口 | 依据 | 必须实测 |
| --- | --- | --- | --- |
| 战利品列表 | GET /lol-loot/v1/player-loot-map | LeagueAkari；Seraphine 的 Rust 版在国服 16.24 实测过 | 国服物品编号和分类 |
| 可做的操作与花费 | GET /lol-loot/v1/recipes/initial-item/{编号} | 同上 | 无特殊 |
| 分解、合成 | POST /lol-loot/v1/recipes/{配方}/craft?repeat=1 | **国服有人实测过这两种** | 返回内容是否一致 |
| 开箱、重铸、钥匙碎片合成 | 同一个接口，配方不同 | 开源工具的用法，**没找到国服实测记录** | 是否成功、返回什么 |
| 任务与领取 | GET /lol-missions/v1/missions，PUT /lol-missions/v1/player/{编号} | LeagueAkari | 领取是否有效 |
| 待选奖励 | /lol-rewards/v1/grants 及其 select | LeagueAkari | 同上 |
| 通行证进度与领取 | /lol-event-hub/v1/events 下的 reward-track、claim-all | LeagueAkari。接口只有“全部领取”，没有领单份 | 国服通行证是否出现在这里 |
| 商城目录 | GET /lol-store/v1/catalog | 两个国服工具在用，见下一节 | 目录是否完整 |
| 购买 | POST /lol-purchase-widget/v2/purchaseItems | 同上 | **先买最便宜的** |
| 购买前问价 | GET /lol-purchase-widget/v1/purchasable-item | 只在接口文档里有，**国服没有实测记录**；没有就退回用刚读到的目录价 | 国服是否存在 |

## 国服商城走哪里

**结论：游戏内商城走本机接口，可以做。腾讯网页上的是另一家店。**

- 国服客户端启动命令行里带着商城服务器地址，形如 hnX-sr.lol.qq.com:8443（LeagueCustomLobby 和 TencentRiotApiReversing 的记录）。本机后台收到购买请求后，再转发给这台服务器。【有来源】
- 两个面向国服的开源工具 lol-blue-essence-shop、lol-chroma-buyer，用的就是上表的目录和购买接口。【有来源】
- 道聚城（daoju.qq.com）是单独的网页商城，部分商品不在客户端目录里，这里看不到。
- 已知国服返回 404 的：/lol-store/v1 下的 promos、wallet、items、get-store-tabs，以及 /lol-purchase-widget/v1/products。所以没有用它们。
- 余额不足之类的失败，后台只回笼统的 500；连续买约 8 件后购买服务可能卡住。所以程序自己先查余额，失败后不重试。

没做：充值、礼包、宝箱、经验加成、购买通行证，都要点“切回官方界面”。也没有批量分解。网页活动不内嵌，只给“浏览器打开活动页”和“官方界面”两个按钮。

## 图标从哪来

真客户端里的图都从本机后台读取，程序不带任何官方图片。路径尽量用后台数据里自带的，不自己拼。

| 类别 | 路径来自 | 依据 |
| --- | --- | --- |
| 英雄头像 | champion-summary.json 的 squarePortraitPath | LeagueAkari 在用；客户端资源镜像里存在 |
| 装备 | items.json 的 iconPath | 同上 |
| 召唤师技能 | summoner-spells.json 的 iconPath | 同上 |
| 符文 | perks.json、perkstyles.json 的 iconPath | 同上 |
| 头像 | v1/profile-icons/{编号}.jpg | 同上 |
| 皮肤大图、炫彩 | skins.json 的 tilePath、chromaPath；选人时用后台给的路径 | 客户端资源镜像 |
| 战利品 | 物品自带的 tilePath；没有就按编号查 loot.json 的 image，再没有就按文件名到 ASSETS/Loot 下找 | /fe/lol-loot 开头的路径在国服返回 404，所以换掉 |
| 商城里的守卫、表情 | ward-skins.json 的 wardImagePath、summoner-emotes.json 的 inventoryIcon | 客户端资源镜像 |
| 任务与通行证奖励 | 接口返回的图片地址 | LeagueAkari |
| 段位徽章 | /fe/lol-static-assets/images/ranked-emblem/emblem-{段位}.png | **把握最小**：文件存在，但能否这样读取没有验证 |

取不到图时显示一枚“棋子”：圆环里放名字的首字，不留空白。

**第一版的问题：** 英雄大图用的 v1/champion-tiles 路径在当前客户端资源里已经不存在，真机上那些位置会是空的。0.2.0 已改用 skins.json 里的路径。英雄头像不受影响。

## 同类开源项目与踩过的坑

| 项目 | 做法 | 对我们有用的点 |
| --- | --- | --- |
| [LeagueAkari](https://github.com/LeagueAkari/LeagueAkari) | Electron 辅助工具，长期支持国服 | 命令行解析与字段名以它为准；只有读请求会重试；选人事件单独订阅时机不对，要订阅全部事件；官方界面可能已关而后台还在，所以缓存上次凭证；WMI 读命令行需要管理员，改用受限权限的系统调用 |
| [League-Unglitch](https://github.com/MaciejGorczyca/League-Unglitch) | 批处理调用 kill-ux、launch-ux | 说明关掉界面后后台约占 100MB 内存、CPU 低于 0.1%；界面 5 到 10 秒可恢复；它写选人中重启界面不算秒退，但见上面“谁把官方界面拉起来” |
| [Mimic](https://github.com/molenzwiebel/Mimic) | 手机远程选人 | 选人、符文、技能的写接口和我们用的相同，证明只靠接口能走完选人 |
| League-of-Legends-Bot 系 | 关界面后挂机 | 只参考 lockfile 要用共享方式打开；自动化部分不采用 |
| Pengu Loader | 往官方界面里注入脚本 | 仍在官方界面内，卡顿来源没有消除，且属于注入，不采用 |

## 接口来源

- 战利品与商城：Seraphine 的 Rust 版、lol-blue-essence-shop、lol-chroma-buyer、LeagueCustomLobby、TencentRiotApiReversing。
- 客户端资源路径：CommunityDragon 镜像（2026-12-22 核对）。
- LeagueAkari 源码：国服可用，冲突时以它为准。
- [KebsCS/lcu-and-riotclient-api](https://github.com/KebsCS/lcu-and-riotclient-api)：2026-10-18 的接口文档，1298 条路径，有换楼层、换位置等新接口。
- [mingweisamuel/lcu-schema](https://github.com/MingweiSamuel/lcu-schema)：970 条路径，较旧，缺少上述新接口，只作对照。

## 规则与账号风险

- Riot 开发者政策：本机客户端接口“不受官方支持”；第三方产品不得在风格和功能上高度相似，不得识别被故意隐藏的玩家，并要求登记。【有来源】因此本程序界面为原创设计，不显示隐藏玩家身份，不公开发布。
- 韩服 2019 年曾禁止使用本机客户端接口的应用。【有来源】
- **国服（腾讯）对“关闭官方界面、用自制界面操作”的态度没有找到公开说明，ACE 反作弊的反应也没有来源。【推测】** 本程序只与本机后台通信，不读写游戏内存、不注入、不改文件，但这不等于没有风险。首次测试请用自定义房间，介意风险可以用小号。

## 界面框架选择：GPUI

四个框架各写了同一屏小样（发布构建，Apple M3 Pro）。

| | GPUI 0.3 | egui 0.38 | iced 0.14 | Slint 1.19 |
| --- | --- | --- | --- | --- |
| 可执行文件 | 8.4 MB | 11.6 MB | 8.1 MB | 11.1 MB |
| 内存 | 71 MB | 63 MB | 65 MB | 108 MB |
| 空闲 CPU | 0% | 0% | 0% | 0% |
| Windows 成熟度 | Zed 编辑器在用，原生 D3D11 与 DirectWrite | wgpu 或 OpenGL | wgpu | 可选多种后端 |
| 中文 | 系统字体回退；输入法组字完整 | 需自带中文字体；输入法较弱 | 系统字体；输入法近期才完善 | 可用 |
| 动画 | 声明式缓动，可限帧；静止时不重绘 | 自己算每帧，动画时整屏重算 | 需自己管理时钟 | 内建 |
| 许可证 | Apache-2.0 | MIT/Apache-2.0 | MIT | GPL、免费署名或商业三选一 |

测量时 Mac 屏幕锁定休眠，窗口没有真正显示，所以只列内存和空闲 CPU，**动画期间的数据无效，没有采用**；内存也可能比亮屏时低。

选 GPUI 的理由：Windows 上走系统原生的图形和文字接口，已有大型产品验证；中文输入法完整；空闲不重绘且未激活窗口自动降帧；视图可以单独刷新，倒计时跳动时英雄列表不用重画。

代价：版本还年轻；在 Mac 上打包 Windows 版缺少微软着色器编译器，为此在 vendor 目录放了一份只改着色器来源的补丁，改为启动时用系统自带的 d3dcompiler_47.dll 编译，**这一步没有在 Windows 上运行过**。
