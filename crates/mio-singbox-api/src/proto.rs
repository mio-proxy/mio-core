//! Hand-defined Prost messages matching `daemon.StartedService` in `started_service.proto`
//! (no `protoc` build tool required).

#[derive(Clone, PartialEq, prost::Message)]
pub struct Empty {}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Version {
    #[prost(string, tag = "1")]
    pub version: String,
    #[prost(int32, tag = "2")]
    pub api_version: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SubscribeStatusRequest {
    #[prost(int64, tag = "1")]
    pub interval: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Status {
    #[prost(uint64, tag = "1")]
    pub memory: u64,
    #[prost(int32, tag = "2")]
    pub goroutines: i32,
    #[prost(int32, tag = "3")]
    pub connections_in: i32,
    #[prost(int32, tag = "4")]
    pub connections_out: i32,
    #[prost(bool, tag = "5")]
    pub traffic_available: bool,
    #[prost(int64, tag = "6")]
    pub uplink: i64,
    #[prost(int64, tag = "7")]
    pub downlink: i64,
    #[prost(int64, tag = "8")]
    pub uplink_total: i64,
    #[prost(int64, tag = "9")]
    pub downlink_total: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct LogMessage {
    #[prost(int32, tag = "1")]
    pub level: i32,
    #[prost(string, tag = "2")]
    pub message: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Log {
    #[prost(message, repeated, tag = "1")]
    pub messages: Vec<LogMessage>,
    #[prost(bool, tag = "2")]
    pub reset: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct GroupItem {
    #[prost(string, tag = "1")]
    pub tag: String,
    #[prost(string, tag = "2")]
    pub r#type: String,
    #[prost(int64, tag = "3")]
    pub url_test_time: i64,
    #[prost(int32, tag = "4")]
    pub url_test_delay: i32,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Group {
    #[prost(string, tag = "1")]
    pub tag: String,
    #[prost(string, tag = "2")]
    pub r#type: String,
    #[prost(bool, tag = "3")]
    pub selectable: bool,
    #[prost(string, tag = "4")]
    pub selected: String,
    #[prost(bool, tag = "5")]
    pub is_expand: bool,
    #[prost(message, repeated, tag = "6")]
    pub items: Vec<GroupItem>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Groups {
    #[prost(message, repeated, tag = "1")]
    pub group: Vec<Group>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct UrlTestRequest {
    #[prost(string, tag = "1")]
    pub outbound_tag: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SelectOutboundRequest {
    #[prost(string, tag = "1")]
    pub group_tag: String,
    #[prost(string, tag = "2")]
    pub outbound_tag: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SetGroupExpandRequest {
    #[prost(string, tag = "1")]
    pub group_tag: String,
    #[prost(bool, tag = "2")]
    pub is_expand: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ClashMode {
    #[prost(string, tag = "3")]
    pub mode: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ClashModeStatus {
    #[prost(string, repeated, tag = "1")]
    pub mode_list: Vec<String>,
    #[prost(string, tag = "2")]
    pub current_mode: String,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct SubscribeConnectionsRequest {
    #[prost(int64, tag = "1")]
    pub interval: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ProcessInfo {
    #[prost(uint32, tag = "1")]
    pub process_id: u32,
    #[prost(int32, tag = "2")]
    pub user_id: i32,
    #[prost(string, tag = "3")]
    pub user_name: String,
    #[prost(string, tag = "4")]
    pub process_path: String,
    #[prost(string, repeated, tag = "5")]
    pub package_names: Vec<String>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct Connection {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub inbound: String,
    #[prost(string, tag = "3")]
    pub inbound_type: String,
    #[prost(int32, tag = "4")]
    pub ip_version: i32,
    #[prost(string, tag = "5")]
    pub network: String,
    #[prost(string, tag = "6")]
    pub source: String,
    #[prost(string, tag = "7")]
    pub destination: String,
    #[prost(string, tag = "8")]
    pub domain: String,
    #[prost(string, tag = "9")]
    pub protocol: String,
    #[prost(string, tag = "10")]
    pub user: String,
    #[prost(string, tag = "11")]
    pub from_outbound: String,
    #[prost(int64, tag = "12")]
    pub created_at: i64,
    #[prost(int64, tag = "13")]
    pub closed_at: i64,
    #[prost(int64, tag = "14")]
    pub uplink: i64,
    #[prost(int64, tag = "15")]
    pub downlink: i64,
    #[prost(int64, tag = "16")]
    pub uplink_total: i64,
    #[prost(int64, tag = "17")]
    pub downlink_total: i64,
    #[prost(string, tag = "18")]
    pub rule: String,
    #[prost(string, tag = "19")]
    pub outbound: String,
    #[prost(string, tag = "20")]
    pub outbound_type: String,
    #[prost(string, repeated, tag = "21")]
    pub chain_list: Vec<String>,
    #[prost(message, optional, tag = "22")]
    pub process_info: Option<ProcessInfo>,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ConnectionEvent {
    #[prost(int32, tag = "1")]
    pub r#type: i32,
    #[prost(string, tag = "2")]
    pub id: String,
    #[prost(message, optional, tag = "3")]
    pub connection: Option<Connection>,
    #[prost(int64, tag = "4")]
    pub uplink_delta: i64,
    #[prost(int64, tag = "5")]
    pub downlink_delta: i64,
    #[prost(int64, tag = "6")]
    pub closed_at: i64,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct ConnectionEvents {
    #[prost(message, repeated, tag = "1")]
    pub events: Vec<ConnectionEvent>,
    #[prost(bool, tag = "2")]
    pub reset: bool,
}

#[derive(Clone, PartialEq, prost::Message)]
pub struct CloseConnectionRequest {
    #[prost(string, tag = "1")]
    pub id: String,
}

pub fn log_level_to_str(level: i32) -> &'static str {
    match level {
        0 => "panic",
        1 => "fatal",
        2 => "error",
        3 => "warn",
        4 => "info",
        5 => "debug",
        6 => "trace",
        _ => "info",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prost::Message;

    #[test]
    fn protobuf_clash_mode_uses_tag_3_and_roundtrips() {
        let msg = ClashMode {
            mode: "global".to_string(),
        };
        let encoded = msg.encode_to_vec();
        // field 3, wire type 2 (length-delimited) => (3 << 3) | 2 = 0x1a
        assert_eq!(encoded[0], 0x1a);
        let decoded = ClashMode::decode(encoded.as_slice()).unwrap();
        assert_eq!(decoded.mode, "global");
    }
}
