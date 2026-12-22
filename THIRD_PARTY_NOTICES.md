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
