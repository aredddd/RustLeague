use std::path::PathBuf;

use mock_lcu::{Mock, Script};
use tokio::io::AsyncBufReadExt;

const HELP: &str = "\
mock-lcu：模拟的英雄联盟客户端后台
  --dir <目录>       写“进程状态”文件的位置，默认 ./mock-run
  --speed <倍数>     剧本速度，默认 1
  --dodges <次数>    前几次选人有人秒退，默认 1
  --rebounds <次数>  官方界面自己弹回的次数，默认 1
  --offline <1>      不下载真图标，全部用占位图
  --scene <名称>     直接跳到 queue/ready/planning/ban/pick/wait/final/eog/penalty/cards/bench/odd/nocards
运行中输入：上面的场景名、restart（后台重启换端口）、ux（官方界面弹回）、quit";

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::io::Result<()> {
    // 真客户端换模式要等一两秒，预览时照着来
    let mut script = Script { room_ms: 1_200, ..Script::default() };
    let (mut dir, mut scene) = (PathBuf::from("mock-run"), None);
    let mut args = std::env::args().skip(1);
    while let Some(key) = args.next() {
        let value = args.next().unwrap_or_default();
        match key.as_str() {
            "--dir" => dir = value.into(),
            "--speed" => script.speed = value.parse().unwrap_or(1.0),
            "--dodges" => script.dodges = value.parse().unwrap_or(1),
            "--rebounds" => script.rebounds = value.parse().unwrap_or(1),
            "--offline" => script.real_art = false,
            "--scene" => scene = Some(value),
            _ => {
                println!("{HELP}");
                return Ok(());
            }
        }
    }
    let mock = Mock::start(&dir, script).await?;
    println!("模拟后台已启动。界面请用：RustLeague --mock {}", dir.display());
    if let Some(scene) = scene {
        mock.jump(&scene, false);
    }
    let mut lines = tokio::io::BufReader::new(tokio::io::stdin()).lines();
    let (mut every, mut shown) = (tokio::time::interval(std::time::Duration::from_millis(200)), 0);
    loop {
        tokio::select! {
            _ = every.tick() => {
                let writes = mock.writes();
                writes[shown..].iter().for_each(|w| println!("收到 {w}"));
                shown = writes.len();
            }
            _ = tokio::signal::ctrl_c() => break,
            line = lines.next_line() => match line?.as_deref().map(str::trim) {
                Some("quit") => break,
                Some("restart") => mock.restart().await?,
                Some("ux") => mock.rebound(),
                Some(scene) => mock.jump(scene, false),
                // 标准输入已关闭（后台运行）：继续服务直到被终止
                None => { tokio::signal::ctrl_c().await?; break }
            }
        }
    }
    for file in ["client.pid", "ux.cmdline", "ux.visible", "lockfile", "remote.url"] {
        let _ = std::fs::remove_file(dir.join(file));
    }
    Ok(())
}
