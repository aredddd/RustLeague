//! 把系统计数器的一堆行合成“这一边占了多少”。

use std::collections::HashMap;

use crate::report::Load;

pub struct Proc {
    pub pid: u32,
    pub name: String,
    /// 100 是占满一个线程
    pub cpu: f64,
    pub memory: f64,
}

/// `engines` 是 GPU Engine 计数器的实例名和占用，名字形如
/// `pid_1234_luid_0x0_0x1_phys_0_eng_0_engtype_3D`。
pub fn load(procs: &[Proc], engines: &[(String, f64)], cores: usize, owns: impl Fn(&str) -> bool) -> Option<Load> {
    let mine: HashMap<u32, &Proc> = procs.iter().filter(|p| owns(clean(&p.name))).map(|p| (p.pid, p)).collect();
    if mine.is_empty() {
        return None;
    }
    // 同一个引擎上各进程相加，再取最忙的引擎，和任务管理器一样
    let mut busy: HashMap<&str, f64> = HashMap::new();
    for (name, value) in engines {
        let Some((pid, engine)) = name.strip_prefix("pid_").and_then(|n| n.split_once('_')) else { continue };
        if pid.parse().is_ok_and(|pid: u32| mine.contains_key(&pid)) {
            *busy.entry(engine).or_default() += value;
        }
    }
    Some(Load {
        count: mine.len() as f64,
        memory_mb: mine.values().map(|p| p.memory).sum::<f64>() / 1024. / 1024.,
        cpu: mine.values().map(|p| p.cpu).sum::<f64>() / cores.max(1) as f64,
        // 整张表是空的说明系统没给这个计数器；有表但没有这几个进程，就是没用显卡
        gpu: (!engines.is_empty()).then(|| busy.values().copied().fold(0., f64::max)),
    })
}

/// 去掉同名进程的“#2”。
fn clean(name: &str) -> &str {
    name.split_once('#').map_or(name, |n| n.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan::{Side, backend};

    fn procs() -> Vec<Proc> {
        let make = |pid, name: &str, cpu, mb| Proc { pid, name: name.into(), cpu, memory: mb * 1024. * 1024. };
        vec![
            make(10, "LeagueClientUx", 8., 100.),
            make(11, "LeagueClientUxRender", 16., 300.),
            make(12, "LeagueClientUxRender#1", 0., 200.),
            make(13, "LeagueClient", 4., 500.),
            make(14, "RustLeague-0.5.0", 2., 90.),
        ]
    }

    #[test]
    fn many_processes_become_one_side() {
        let engines: Vec<(String, f64)> = [
            ("pid_10_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 2.),
            ("pid_11_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 3.),
            ("pid_11_luid_0x0_0xB_phys_0_eng_0_engtype_3D", 4.),
            ("pid_1_luid_0x0_0xA_phys_0_eng_0_engtype_3D", 90.),
        ]
        .map(|(n, v)| (n.to_string(), v))
        .into();
        let load_of = |owns: &dyn Fn(&str) -> bool| load(&procs(), &engines, 8, owns);
        let official = load_of(&|n| Side::Official.owns(n)).unwrap();
        assert_eq!(official, Load { count: 3., memory_mb: 600., cpu: 3., gpu: Some(5.) });
        assert_eq!(load_of(&|n| Side::Ours.owns(n)).unwrap().gpu, Some(0.));
        assert_eq!(load_of(&backend).unwrap().memory_mb, 500.);
        assert!(load_of(&|_| false).is_none());
        assert_eq!(load(&procs(), &[], 8, backend).unwrap().gpu, None);
    }
}
