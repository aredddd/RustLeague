use std::fmt;

/// 连接后台所需的凭证。`Debug` 故意不输出密码和端口。
#[derive(Clone, PartialEq, Eq)]
pub struct Credentials {
    pub port: u16,
    pub token: String,
    /// LeagueClient.exe 的进程号；命令行里叫 app-pid。
    pub pid: u32,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Credentials(pid={}, 已隐藏)", self.pid)
    }
}

/// 从 LeagueClientUx.exe 的命令行解析。参数可能被引号包住，也可能没有。
pub fn parse_command_line(line: &str) -> Option<Credentials> {
    let port = arg(line, "--app-port=")?.parse().ok()?;
    let token = arg(line, "--remoting-auth-token=")?;
    let pid = arg(line, "--app-pid=")?.parse().ok()?;
    (port != 0).then_some(Credentials { port, token, pid })
}

/// 大区编号，例如 HN10。国服战绩服务器按它区分。
pub fn parse_platform(line: &str) -> Option<String> {
    arg(line, "--rso_platform_id=")
}

fn arg(line: &str, key: &str) -> Option<String> {
    // 必须是一个完整参数名：前一个字符是行首、空白或引号。
    // 否则 `--app-port=` 可能误命中 `--riotclient-app-port=` 之类的长参数。
    let mut from = 0;
    while let Some(i) = line[from..].find(key) {
        let at = from + i;
        let boundary = line[..at].chars().next_back().is_none_or(|c| c.is_whitespace() || c == '"');
        if boundary {
            let value: String =
                line[at + key.len()..].chars().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
            return (!value.is_empty()).then_some(value);
        }
        from = at + key.len();
    }
    None
}

/// 解析 lockfile：`LeagueClient:<pid>:<port>:<password>:https`
pub fn parse_lockfile(text: &str) -> Option<Credentials> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    let [_, pid, port, token, "https"] = parts[..] else { return None };
    let (pid, port) = (pid.parse().ok()?, port.parse().ok()?);
    (!token.is_empty() && port != 0).then(|| Credentials { port, token: token.into(), pid })
}

#[cfg(test)]
mod tests {
    use super::*;

    const UX: &str = r#""D:/WeGameApps/英雄联盟/LeagueClient/LeagueClientUx.exe" "--riotclient-auth-token=RC_tok-1" "--riotclient-app-port=50001" "--no-rads" "--region=TENCENT" "--rso_platform_id=HN10" "--remoting-auth-token=aB3_x-Yz9" "--app-port=50002" "--install-directory=D:\WeGameApps" "--app-pid=4321""#;

    #[test]
    fn parses_quoted_command_line() {
        let c = parse_command_line(UX).unwrap();
        assert_eq!((c.port, c.token.as_str(), c.pid), (50002, "aB3_x-Yz9", 4321));
    }

    #[test]
    fn reads_the_platform() {
        assert_eq!(parse_platform(UX).as_deref(), Some("HN10"));
        assert_eq!(parse_platform("LeagueClientUx.exe --app-port=1"), None);
    }

    #[test]
    fn parses_unquoted_command_line() {
        let c = parse_command_line("LeagueClientUx.exe --app-port=1234 --app-pid=9 --remoting-auth-token=t").unwrap();
        assert_eq!(c.port, 1234);
    }

    #[test]
    fn does_not_confuse_riot_client_port() {
        assert!(parse_command_line(r#""--riotclient-app-port=1" "--remoting-auth-token=t" "--app-pid=2""#).is_none());
        assert!(parse_command_line("").is_none());
    }

    #[test]
    fn parses_lockfile() {
        let c = parse_lockfile("LeagueClient:77:50002:pw_1:https\n").unwrap();
        assert_eq!((c.pid, c.port, c.token.as_str()), (77, 50002, "pw_1"));
        assert!(parse_lockfile("LeagueClient:77:50002").is_none());
        assert!(parse_lockfile("LeagueClient:77:0:pw:https").is_none());
    }

    #[test]
    fn debug_never_leaks_secret() {
        let shown = format!("{:?}", parse_command_line(UX).unwrap());
        assert!(!shown.contains("aB3_x-Yz9") && !shown.contains("50002"));
    }
}
