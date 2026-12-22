//! 国服大区与战绩服务器。主机名来自 LeagueAkari 内置表（MIT，见 THIRD_PARTY_NOTICES.md）。
//! 2026-12-23 从 Mac 上逐个连过：证书有效，不带凭据都返回 401，说明主机在用。

use crate::net::Origin;

macro_rules! regions {
    ($($name:ident $code:literal $label:literal $host:literal),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Region { $($name),* }

        impl Region {
            pub const ALL: &[Region] = &[$(Region::$name),*];

            /// 客户端用的大区编号，例如 HN10。
            pub fn code(self) -> &'static str {
                match self { $(Region::$name => $code),* }
            }

            pub fn label(self) -> &'static str {
                match self { $(Region::$name => $label),* }
            }

            pub(crate) fn origin(self) -> Origin {
                let host = match self { $(Region::$name => $host),* };
                Origin::parse(&format!("https://{host}.lol.qq.com:21019")).expect("固定的合法地址")
            }
        }
    };
}

regions! {
    Hn1 "HN1" "艾欧尼亚" "hn1-k8s-sgp",
    Hn10 "HN10" "黑色玫瑰" "hn10-k8s-sgp",
    Nj100 "NJ100" "联盟一区" "nj100-sgp",
    Gz100 "GZ100" "联盟二区" "gz100-sgp",
    Cq100 "CQ100" "联盟三区" "cq100-sgp",
    Tj100 "TJ100" "联盟四区" "tj100-sgp",
    Tj101 "TJ101" "联盟五区" "tj101-sgp",
    Bgp2 "BGP2" "峡谷之巅" "bgp2-k8s-sgp",
}

impl Region {
    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|r| r.code().eq_ignore_ascii_case(code.trim()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_region_has_a_valid_host() {
        for region in Region::ALL {
            region.origin();
            assert_eq!(Region::parse(&region.code().to_lowercase()), Some(*region));
        }
        assert_eq!(Region::parse("KR"), None);
    }
}
