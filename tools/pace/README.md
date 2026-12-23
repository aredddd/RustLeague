# 真实窗口出帧测量

只在 Mac 上用。开一个真窗口，在选人格子上来回滚，记下每帧真正上屏的时刻（Metal 报的），以及程序每次刷新和绘制的耗时。结果见 docs/report-0.5.1.md。

```sh
mkdir -p /tmp/pace
cargo build --release -p app --features shots --bin pace -j4
clang -O2 -fobjc-arc -dynamiclib -framework Metal -framework QuartzCore -framework Foundation -o /tmp/pace/present.dylib tools/pace/present.m
python3 tools/pace/run.py /tmp/pace 3 限速=target/release/pace:back:40 现在=target/release/pace:app:40
```

模式和参数见 crates/app/src/bin/pace.rs 开头。末尾加 :rec 是边录屏边测，要自己准备录屏程序。测的时候别编译、别开别的重活：同机负载高时，主线程会被晾几十到几百毫秒。
