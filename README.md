# lol-client-rs（界面名：轻端）

自用项目，只在本地，未发布。用 Rust 写的英雄联盟国服客户端界面，替代官方界面进程。不含浏览器内核。只和本机客户端后台通信，不读写游戏内存、不注入、不改客户端文件、不做对局内功能，也不自动接受对局或自动选英雄。

目前只在 Mac 上配模拟后台跑通过，**没有在 Windows 或真实客户端上运行过**。实测步骤见 [docs/windows-test.md](docs/windows-test.md)。

- 能做什么、哪些必须实测：[docs/feasibility.md](docs/feasibility.md)
- 视觉规范：[docs/design.md](docs/design.md)
- 截图：[docs/screenshots](docs/screenshots)

## 在 Mac 上配模拟后台运行

开两个终端，都在仓库根目录。Rust 装在用户目录，没有改 PATH，所以先加载一次环境。

```sh
source ~/.cargo/env
cargo run -p mock-lcu -- --dir mock-run
```

```sh
source ~/.cargo/env
cargo run -p app --bin lol-client -- --mock mock-run
```

界面打开后可以自己点着走完一局：开始匹配、接受、选人、对局、结算。默认第一次选人会有人秒退，用来演示退回排队。

想直接跳到某一屏，在模拟后台的终端里输入下面的词再回车：queue、ready、planning、ban、pick、wait、final、eog、penalty。另外 restart 模拟后台重启换端口，ux 模拟官方界面弹回，quit 退出。

## 重新生成截图

```sh
cargo run -p app --features shots --bin shots -- docs/screenshots
SHOT_SIZE=1240x760 cargo run -p app --features shots --bin shots -- /tmp/small ban history
```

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
cargo xwin build --release -p app --bin lol-client --target x86_64-pc-windows-msvc -j4
mkdir -p dist && cp target/x86_64-pc-windows-msvc/release/lol-client.exe dist/
```

## 代码结构

| 目录 | 内容 |
| --- | --- |
| crates/lcu | 找到后台、HTTPS 与 WebSocket 连接、数据类型 |
| crates/flow | 状态机：阶段、选人、关闭官方界面的防循环、一次性操作 |
| crates/app | 界面、托盘、看门狗、诊断日志 |
| crates/mock-lcu | 模拟后台，真实的 HTTPS 与 WebSocket，自签证书 |
| vendor/gpui_renderer_d3d11 | 图形库补丁，改为启动时编译着色器，因为 Mac 上没有微软的编译器 |

锁定、禁用、接受对局只发送一次。没收到回复时先查后台状态再告诉你结果，不会自动重发。

## 性能

Mac（Apple M3 Pro）发布构建，配模拟数据实测。测量时屏幕锁着，窗口没有真正显示，所以动画期间的占用和帧率没有有效数据，亮屏时内存也可能更高。这些不是 Windows 上的结果。

| 项目 | 数值 |
| --- | --- |
| 启动到窗口打开 | 0.36 秒 |
| 大厅空闲 | 49 MB，CPU 0.00% |
| 选人倒计时中 | 49 MB，CPU 0.16% |
| 对局中（窗口已关，留在托盘） | 49 MB，CPU 0.00% |
| 结算 | 80 MB，CPU 0.00% |

## 诊断日志

Windows 上在 %LOCALAPPDATA%\qingduan\log.txt，上一次的是同目录 log.old.txt。只记阶段变化、接口路径和结果，不记端口、密码、聊天内容。
