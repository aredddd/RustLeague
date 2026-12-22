//! WebSocket 事件流（WAMP 1.0：订阅 `[5, 事件名]`，推送 `[8, 事件名, {uri, eventType, data}]`）。

use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, value::RawValue};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_tungstenite::{
    WebSocketStream, client_async_with_config,
    tungstenite::{Message, client::IntoClientRequest, http::header, protocol::WebSocketConfig},
};

use crate::{HttpError, LcuHttp};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum EventKind {
    Create,
    Update,
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct WsEvent {
    pub uri: String,
    pub kind: EventKind,
    pub data: Value,
}

pub struct LcuSocket(WebSocketStream<TlsStream<TcpStream>>);

impl LcuSocket {
    pub async fn connect(http: &LcuHttp) -> Result<Self, HttpError> {
        let mut request = "wss://127.0.0.1/".into_client_request().map_err(|_| HttpError::NotSent)?;
        request.headers_mut().insert(header::AUTHORIZATION, http.auth().clone());
        // 好友列表、战利品之类的推送可能很大，放宽单条上限。
        let config = WebSocketConfig::default()
            .max_message_size(Some(64 << 20))
            .max_frame_size(Some(64 << 20));
        let stream = http.open_tls().await?;
        let (mut socket, _) =
            client_async_with_config(request, stream, Some(config)).await.map_err(|_| HttpError::NotSent)?;
        // LeagueAkari 的经验：单独订阅 champ-select 系列会错过时机，所以订阅全部，再在本地过滤。
        socket.send(Message::text(r#"[5,"OnJsonApiEvent"]"#)).await.map_err(|_| HttpError::NotSent)?;
        Ok(Self(socket))
    }

    /// 返回 `None` 表示连接已断开。不关心的事件只做一次浅解析就丢掉。
    pub async fn next(&mut self, wanted: impl Fn(&str) -> bool) -> Option<WsEvent> {
        loop {
            match self.0.next().await? {
                Ok(Message::Text(text)) => {
                    if let Some(event) = parse_frame(&text, &wanted) {
                        return Some(event);
                    }
                }
                Ok(Message::Close(_)) | Err(_) => return None,
                Ok(_) => {}
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawEvent<'a> {
    uri: String,
    event_type: EventKind,
    #[serde(borrow)]
    data: Option<&'a RawValue>,
}

fn parse_frame(text: &str, wanted: &impl Fn(&str) -> bool) -> Option<WsEvent> {
    let (code, _, event): (u8, &RawValue, RawEvent) = serde_json::from_str(text).ok()?;
    if code != 8 || !wanted(&event.uri) {
        return None;
    }
    let data = event.data.and_then(|d| serde_json::from_str(d.get()).ok()).unwrap_or(Value::Null);
    Some(WsEvent { uri: event.uri, kind: event.event_type, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_wanted_event() {
        let text = r#"[8,"OnJsonApiEvent",{"data":"Lobby","eventType":"Update","uri":"/lol-gameflow/v1/gameflow-phase"}]"#;
        let e = parse_frame(text, &|_| true).unwrap();
        assert_eq!((e.kind, e.data.as_str()), (EventKind::Update, Some("Lobby")));
        assert!(parse_frame(text, &|_| false).is_none());
    }

    #[test]
    fn ignores_malformed_frames() {
        for bad in ["", "[]", "[5,\"x\"]", "{}", r#"[8,"x",{"uri":1}]"#, r#"[8,"x",{"uri":"a","eventType":"Boom"}]"#] {
            assert!(parse_frame(bad, &|_| true).is_none(), "{bad}");
        }
    }

    #[test]
    fn delete_without_data_becomes_null() {
        let e = parse_frame(r#"[8,"x",{"uri":"/a","eventType":"Delete","data":null}]"#, &|_| true).unwrap();
        assert_eq!((e.kind, e.data), (EventKind::Delete, Value::Null));
    }
}
