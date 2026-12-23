# 第三方许可

## LeagueAkari

来源：https://github.com/LeagueAkari/LeagueAkari ，MIT 许可。没有照搬源文件，以下部分是对照其 TypeScript 实现用 Rust 改写的：

- crates/insights/src/draft.rs、loadout.rs：推荐打分、小样本处理、对位出装对比
- crates/insights/src/players.rs：按近期同队次数推断组队
- crates/insights/src/record.rs：两种战绩格式的字段对应与胜负判定
- crates/insights/src/qq.rs：掌盟统计接口的字段含义
- crates/insights/src/region.rs：国服各大区战绩服务器的主机名

原许可全文：

```
MIT License

Copyright (c) 2026 Hanxven

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## gpui_renderer_d3d11

来源：https://github.com/zed-industries/gpui ，crates.io 上的 0.3.0 版，Apache License 2.0。整个放在 vendor/gpui_renderer_d3d11，许可全文是同目录的 LICENSE-APACHE。

相对原版改了三个文件，代码里标了“本仓库补丁”：

- build.rs：不在 Windows 上编译时，跳过预编译着色器
- src/directx_renderer.rs：没有预编译着色器时，启动后用系统自带的 d3dcompiler_47.dll 现编
- Cargo.toml：为上一条多开一个 windows 库的功能项

## 得意黑（Smiley Sans）

来源：https://github.com/atelier-anchor/smiley-sans ，版权归 atelierAnchor 所有，SIL Open Font License 1.1。许可全文见 crates/app/assets/SmileySans-LICENSE.txt。

crates/app/assets/RustLeagueDisplay.otf 由它修改而来。按许可里保留字体名的要求，改名为 RustLeague Display。这个字体文件仍按 SIL OFL 1.1 授权，不适用本项目的 MIT。

## Rust 依赖

其余依赖由 Cargo 下载，不在仓库里，版本见 Cargo.lock，各按自己的许可证。

## PresentMon

对比工具打包时会从 https://github.com/GameTechDev/PresentMon 下载官方程序，MIT 许可，原文随压缩包附上。仓库里没有它的文件。

## 不是开源素材的部分

- docs/screenshots 里的英雄原画、皮肤、图标、段位徽章等，以及英雄联盟的名称和商标，归 Riot Games 所有。
- crates/mock-lcu/data 里的英雄、装备、符文等资料来自 Riot 的 Data Dragon；remote 目录里是从 OP.GG 和掌盟接口截取的少量样本，只供测试。它们归各自的来源所有。

这些都不在本项目的 MIT 授权范围内。
