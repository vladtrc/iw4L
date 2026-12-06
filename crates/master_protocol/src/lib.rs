#![forbid(unsafe_code)]

use core::{fmt, str::FromStr};

pub mod budget;

// Shared QUIC stream framing and relay transfer operations. The wire codec
// remains usable without a transport runtime.
#[cfg(feature = "quinn-stream")]
pub mod stream {
    use super::{
        ControlFrame, MAX_BOOTSTRAP_STREAM_BYTES, decode_stream_payload, encode_stream_frame,
        stream_frame_len,
    };
    use core::time::Duration;

    type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

    pub async fn read_transfer(
        recv: &mut quinn::RecvStream,
        progress: Duration,
    ) -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        loop {
            let chunk = tokio::time::timeout(progress, recv.read_chunk(16 * 1024, true))
                .await
                .map_err(|_| "transfer progress deadline")??;
            let Some(chunk) = chunk else {
                return Ok(bytes);
            };
            if chunk.bytes.is_empty()
                || bytes.len() + chunk.bytes.len() > MAX_BOOTSTRAP_STREAM_BYTES
            {
                return Err("transfer byte budget exceeded".into());
            }
            bytes.extend_from_slice(&chunk.bytes);
        }
    }

    pub async fn write_transfer(
        send: &mut quinn::SendStream,
        bytes: &[u8],
        progress: Duration,
    ) -> Result<()> {
        let mut offset = 0;
        while offset < bytes.len() {
            let end = (offset + 16 * 1024).min(bytes.len());
            let written = tokio::time::timeout(progress, send.write(&bytes[offset..end]))
                .await
                .map_err(|_| "transfer progress deadline")??;
            if written == 0 {
                return Err("transfer made no progress".into());
            }
            offset += written;
        }
        send.finish()?;
        if let Some(code) = tokio::time::timeout(progress, send.stopped())
            .await
            .map_err(|_| "transfer acknowledgement deadline")??
        {
            return Err(format!("transfer refused with code {code}").into());
        }
        Ok(())
    }

    pub async fn read_owned_frame(
        mut recv: quinn::RecvStream,
    ) -> (quinn::RecvStream, Result<ControlFrame>) {
        let frame = read_frame(&mut recv).await;
        (recv, frame)
    }

    pub async fn read_frame(recv: &mut quinn::RecvStream) -> Result<ControlFrame> {
        let mut header = [0_u8; 4];
        recv.read_exact(&mut header).await?;
        let len = stream_frame_len(header)?;
        let mut body = vec![0_u8; len];
        recv.read_exact(&mut body).await?;
        Ok(decode_stream_payload(&body)?)
    }

    pub async fn write_frame(
        send: &mut quinn::SendStream,
        frame: &ControlFrame,
        deadline: Option<Duration>,
    ) -> Result<()> {
        let encoded = encode_stream_frame(frame)?;
        if let Some(deadline) = deadline {
            tokio::time::timeout(deadline, send.write_all(&encoded))
                .await
                .map_err(|_| "control write deadline")??;
        } else {
            send.write_all(&encoded).await?;
        }
        Ok(())
    }
}

pub const PROTOCOL_VERSION: u16 = 12;
pub const ALPN: &[u8] = b"iw4l-master/12";
pub const MAX_CONTROL_BYTES: usize = 16 * 1024;
pub const MAX_OPAQUE_PAYLOAD: usize = 1100;

pub const MAX_BOOTSTRAP_PAYLOAD: usize = 256 * 1024;
pub const MAX_BOOTSTRAP_STREAM_BYTES: usize = 2 + 16 + MAX_BOOTSTRAP_PAYLOAD;

pub const MAX_RELAY_UNI_STREAMS: u32 = 8;
pub const MAX_CONCURRENT_BOOTSTRAP: u32 = 4;
pub const MAX_SESSION_MEMBERS: u8 = 18;
pub const MAX_ADVERT_NAME_BYTES: usize = 48;
pub const MAX_MAP_BYTES: usize = 64;
pub const MAX_MODE_BYTES: usize = 24;
pub const MAX_BUILD_BYTES: usize = 64;
pub const MAX_PLAYER_NAME_BYTES: usize = 64;
pub const MAX_LIST_ADVERTS: usize = 128;

pub const SESSION_IDLE: core::time::Duration = core::time::Duration::from_secs(90);
pub const SESSION_KEEP_ALIVE: core::time::Duration = core::time::Duration::from_secs(1);

const MAGIC: [u8; 4] = *b"IW4M";
const HEADER_BYTES: usize = 17;
const STREAM_LEN_BYTES: usize = 4;

const KIND_HELLO: u8 = 0;
const KIND_REQUEST: u8 = 1;
const KIND_RESPONSE: u8 = 2;
const KIND_ROOM_VIEW: u8 = 3;
const KIND_CLOSED: u8 = 4;
const KIND_PEER_EVENT: u8 = 5;

const TAG_STATUS: u8 = 1;
const TAG_CREATE_ROOM: u8 = 2;
const TAG_JOIN_ROOM: u8 = 3;
const TAG_LEAVE_ROOM: u8 = 4;
const TAG_SET_OPTIONS: u8 = 5;
const TAG_START_MATCH: u8 = 6;
const TAG_END_MATCH: u8 = 7;
const TAG_CLOSE_ROOM: u8 = 8;
const TAG_LIST_ROOMS: u8 = 9;
const TAG_HOST_WORLD_READY: u8 = 10;
const TAG_MAP_LOADED: u8 = 11;
const TAG_BOOTSTRAP_APPLIED: u8 = 12;
const TAG_ENTER_MATCH: u8 = 13;
const TAG_VOTE_TO_SKIP: u8 = 14;
const TAG_SET_PASSWORD: u8 = 16;
const TAG_POPULATION: u8 = 17;
pub const MAX_PASSWORD_BYTES: usize = 64;
const TAG_ADMISSION_FAILED: u8 = 15;
const TAG_ERROR: u8 = 0x7f;

const EVENT_HOST_WORLD_READY: u8 = 1;
const EVENT_MAP_LOADED: u8 = 2;
const EVENT_BOOTSTRAP_APPLIED: u8 = 3;
const EVENT_ENTER_MATCH: u8 = 4;
const EVENT_VOTE_TO_SKIP: u8 = 5;
const EVENT_ADMISSION_FAILED: u8 = 6;

macro_rules! id_type {
    ($name:ident, $len:expr) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(pub [u8; $len]);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                for byte in self.0 {
                    write!(f, "{byte:02x}")?;
                }
                Ok(())
            }
        }

        impl FromStr for $name {
            type Err = ProtocolError;

            fn from_str(raw: &str) -> Result<Self, ProtocolError> {
                if raw.len() != $len * 2 || !raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                    return Err(ProtocolError::InvalidId);
                }
                let mut bytes = [0; $len];
                for (index, byte) in bytes.iter_mut().enumerate() {
                    *byte = u8::from_str_radix(&raw[index * 2..index * 2 + 2], 16)
                        .map_err(|_| ProtocolError::InvalidId)?;
                }
                Ok(Self(bytes))
            }
        }
    };
}

id_type!(AdvertId, 16);
id_type!(MemberId, 16);

/// Canonical family tokens, independent of the games installed on the service.
/// Private storage keeps locally constructed and decoded inventories bounded.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ContentFamilies(Vec<String>);

impl ContentFamilies {
    pub const MAX_FAMILIES: usize = 64;
    pub const MAX_TOKEN_BYTES: usize = 64;

    fn valid_token(token: &str) -> bool {
        !token.is_empty()
            && token.len() <= Self::MAX_TOKEN_BYTES
            && token
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
    }
    pub fn from_families<I, S>(families: I) -> Result<Self, ProtocolError>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut values = std::collections::BTreeSet::new();
        for family in families {
            let token = family.as_ref();
            if !Self::valid_token(token) {
                return Err(ProtocolError::InvalidBody);
            }
            values.insert(token.to_owned());
            if values.len() > Self::MAX_FAMILIES {
                return Err(ProtocolError::LengthExceeded(values.len()));
            }
        }
        Ok(Self(values.into_iter().collect()))
    }
    pub fn family(name: &str) -> Option<Self> {
        Self::from_families([name]).ok()
    }
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
    pub fn map_family(map: &str) -> &str {
        map.split_once(':').map_or("iw4", |(family, _)| family)
    }
    pub fn for_map(map: &str) -> Option<Self> {
        Self::family(Self::map_family(map))
    }
    pub fn contains_family(&self, family: &str) -> bool {
        self.0
            .binary_search_by(|token| token.as_str().cmp(family))
            .is_ok()
    }
    pub fn contains(&self, other: &Self) -> bool {
        other.iter().all(|family| self.contains_family(family))
    }
    pub fn missing_from(&self, have: &Self) -> Self {
        Self(
            self.0
                .iter()
                .filter(|family| !have.contains_family(family))
                .cloned()
                .collect(),
        )
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn write(&self, out: &mut Writer) {
        out.u8(self.0.len() as u8);
        for token in &self.0 {
            // Construction and decoding enforce these bounds.
            out.string(token, Self::MAX_TOKEN_BYTES)
                .expect("validated family token");
        }
    }
    fn read(input: &mut Reader<'_>) -> Result<Self, ProtocolError> {
        let count = input.u8()? as usize;
        if count > Self::MAX_FAMILIES {
            return Err(ProtocolError::LengthExceeded(count));
        }
        let mut tokens: Vec<String> = Vec::with_capacity(count);
        for _ in 0..count {
            let token = input.string(Self::MAX_TOKEN_BYTES)?;
            if !Self::valid_token(&token)
                || tokens.last().is_some_and(|previous| previous >= &token)
            {
                return Err(ProtocolError::InvalidBody);
            }
            tokens.push(token);
        }
        Ok(Self(tokens))
    }
}

macro_rules! wire_unit_enum {
    ($name:ident { $($tag:literal => $variant:ident),+ $(,)? }) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name { $($variant),+ }

        impl $name {
            fn wire(self) -> u8 {
                match self { $(Self::$variant => $tag),+ }
            }

            fn from_wire(value: u8) -> Result<Self, ProtocolError> {
                match value {
                    $($tag => Ok(Self::$variant),)+
                    _ => Err(ProtocolError::InvalidBody),
                }
            }
        }
    };
}

// A single schema defines the field order in both directions. All bounded
// string reads/writes and semantic validation retain the existing wire rules.
macro_rules! wire_type {
    (text($limit:ident)) => { String };
    (advert_cursor) => { Option<AdvertId> };
    (advert_list) => { Vec<Advert> };
    ($ty:ident) => { $ty };
}

macro_rules! write_field {
    ($out:ident, $value:ident, text($limit:ident)) => { $out.string($value, $limit)? };
    ($out:ident, $value:ident, bool) => { $out.u8(u8::from(*$value)) };
    ($out:ident, $value:ident, AdvertId) => { $out.bytes(&$value.0) };
    ($out:ident, $value:ident, MemberId) => { $out.bytes(&$value.0) };
    ($out:ident, $value:ident, ContentFamilies) => { $value.write($out) };
    ($out:ident, $value:ident, AdmissionFailure) => { encode_admission_failure($value, $out)? };
    ($out:ident, $value:ident, StatusResponse) => { encode_status($value, $out)? };
    ($out:ident, $value:ident, RoomView) => { encode_room_view($value, $out)? };
    ($out:ident, $value:ident, ServiceError) => { encode_service_error($value, $out)? };
    ($out:ident, $value:ident, advert_cursor) => { write_advert_cursor($out, *$value) };
    ($out:ident, $value:ident, advert_list) => { write_advert_list($out, $value)? };
    ($out:ident, $value:ident, $ty:ident) => { $out.$ty(*$value) };
}

macro_rules! read_field {
    ($body:ident, text($limit:ident)) => { $body.string($limit)? };
    ($body:ident, bool) => { bool_byte($body.u8()?)? };
    ($body:ident, AdvertId) => { AdvertId($body.array()?) };
    ($body:ident, MemberId) => { MemberId($body.array()?) };
    ($body:ident, ContentFamilies) => { ContentFamilies::read($body)? };
    ($body:ident, AdmissionFailure) => { decode_admission_failure($body)? };
    ($body:ident, StatusResponse) => { decode_status($body)? };
    ($body:ident, RoomView) => { decode_room_view($body)? };
    ($body:ident, ServiceError) => { decode_service_error($body)? };
    ($body:ident, advert_cursor) => { read_advert_cursor($body)? };
    ($body:ident, advert_list) => { read_advert_list($body)? };
    ($body:ident, $ty:ident) => { $body.$ty()? };
}

macro_rules! wire_enum {
    (
        $(#[$meta:meta])*
        $name:ident, $encode:ident, $decode:ident, $unknown:ident $(, $validate:path)?;
        $(
            $tag:tt => $variant:ident
                $( ( $tuple_ty:ident $(($tuple_limit:ident))? ) )?
                $( { $( $field:ident : $ty:ident $(($limit:ident))? ),+ $(,)? } )?
        ),+ $(,)?
    ) => {
        $(#[$meta])*
        pub enum $name {
            $(
                $variant
                    $( ( wire_type!($tuple_ty $(($tuple_limit))?) ) )?
                    $( { $( $field: wire_type!($ty $(($limit))?) ),+ } )?
            ),+
        }

        fn $encode(value: &$name, out: &mut Writer) -> Result<(), ProtocolError> {
            $($validate(value)?;)?
            $(
                wire_enum!(@encode_if value, out, $name, $tag => $variant
                    $( ( $tuple_ty $(($tuple_limit))? ) )?
                    $( { $( $field : $ty $(($limit))? ),+ } )?
                );
            )+
            unreachable!()
        }

        fn $decode(body: &mut Reader<'_>) -> Result<$name, ProtocolError> {
            let value = match body.u8()? {
                $(
                    $tag => $name::$variant
                        $( ( read_field!(body, $tuple_ty $(($tuple_limit))?) ) )?
                        $( { $( $field: read_field!(body, $ty $(($limit))?) ),+ } )?
                ),+,
                _tag => return Err(wire_enum!(@unknown $unknown, _tag)),
            };
            $($validate(&value)?;)?
            Ok(value)
        }
    };
    (@encode_if $value:ident, $out:ident, $name:ident, $tag:tt => $variant:ident) => {
        if let $name::$variant = $value {
            $out.u8($tag);
            return Ok(());
        }
    };
    (@encode_if $value:ident, $out:ident, $name:ident, $tag:tt => $variant:ident ( $ty:ident $(($limit:ident))? )) => {
        if let $name::$variant(inner) = $value {
            $out.u8($tag);
            write_field!($out, inner, $ty $(($limit))?);
            return Ok(());
        }
    };
    (@encode_if $value:ident, $out:ident, $name:ident, $tag:tt => $variant:ident { $( $field:ident : $ty:ident $(($limit:ident))? ),+ }) => {
        if let $name::$variant { $( $field ),+ } = $value {
            $out.u8($tag);
            $( write_field!($out, $field, $ty $(($limit))?); )+
            return Ok(());
        }
    };
    (@unknown UnknownTag, $tag:ident) => { ProtocolError::UnknownTag($tag) };
    (@unknown InvalidBody, $_tag:ident) => { ProtocolError::InvalidBody };
}

wire_enum! {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    AdmissionFailure, encode_admission_failure, decode_admission_failure, InvalidBody;
    1 => Deadline,
    2 => Cancelled,
    3 => MapContent { host: u64, peer: u64 },
    4 => WeaponRegistry { host: u64, peer: u64 },
    5 => ClassRegistry { host: u64, peer: u64 },
}

impl fmt::Display for AdmissionFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Deadline => write!(f, "peer admission deadline"),
            Self::Cancelled => write!(f, "peer admission cancelled"),
            Self::MapContent { host, peer } => {
                write!(f, "map content mismatch: host={host:016x} peer={peer:016x}")
            }
            Self::WeaponRegistry { host, peer } => write!(
                f,
                "weapon table mismatch: host={host:016x} peer={peer:016x}"
            ),
            Self::ClassRegistry { host, peer } => write!(
                f,
                "class catalog mismatch: host={host:016x} peer={peer:016x}; use the same game build as the host"
            ),
        }
    }
}

wire_unit_enum!(EndpointRole { 0 => Cli, 1 => Host, 2 => Join });

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlHello {
    pub protocol_version: u16,
    pub game_protocol: u32,
    pub role: EndpointRole,
    pub build: String,
    pub player_name: String,
}

wire_unit_enum!(RoomPhase { 0 => Gathering, 1 => Loading, 2 => Running });

impl RoomPhase {
    pub const fn in_match(self) -> bool {
        !matches!(self, Self::Gathering)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoomView {
    pub room_id: AdvertId,
    pub name: String,
    pub host: MemberId,
    pub members: Vec<MemberId>,
    pub member_names: std::collections::HashMap<MemberId, String>,
    pub map: String,
    pub mode: String,
    pub joinable: bool,
    pub revision: u64,
    pub epoch: u32,
    pub phase: RoomPhase,
    pub max_players: u8,
    pub requires: ContentFamilies,
    pub available: ContentFamilies,
    pub password_protected: bool,
}

impl RoomView {
    pub fn advert(&self) -> Advert {
        Advert {
            id: self.room_id,
            name: self
                .member_names
                .get(&self.host)
                .cloned()
                .unwrap_or_else(|| self.name.clone()),
            map: self.map.clone(),
            mode: self.mode.clone(),
            players: u8::try_from(self.members.len()).unwrap_or(MAX_SESSION_MEMBERS),
            max_players: self.max_players,
            locked: !self.joinable,
            in_match: self.phase.in_match(),
            requires: self.requires.clone(),
            available: self.available.clone(),
            password_protected: self.password_protected,
            generation: self.revision,
        }
    }

    pub fn contains(&self, member_id: MemberId) -> bool {
        self.members.contains(&member_id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Advert {
    pub id: AdvertId,
    pub name: String,
    pub map: String,
    pub mode: String,
    pub players: u8,
    pub max_players: u8,

    pub locked: bool,

    pub in_match: bool,
    pub requires: ContentFamilies,
    pub available: ContentFamilies,
    pub password_protected: bool,
    pub generation: u64,
}

impl Advert {
    pub const fn allows_join_request(&self) -> bool {
        request_join_allowed(self.locked)
    }
}

pub const fn request_join_allowed(locked: bool) -> bool {
    !locked
}

wire_enum! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    RequestBody, encode_request_body, decode_request_body, UnknownTag, validate_request;
    TAG_STATUS => Status,
    TAG_POPULATION => Population { online: bool },
    TAG_CREATE_ROOM => CreateRoom {
        name: text(MAX_ADVERT_NAME_BYTES), map: text(MAX_MAP_BYTES), mode: text(MAX_MODE_BYTES),
        max_players: u8, requires: ContentFamilies, available: ContentFamilies, password: text(MAX_PASSWORD_BYTES),
    },
    TAG_JOIN_ROOM => JoinRoom { room_id: AdvertId, have: ContentFamilies, password: text(MAX_PASSWORD_BYTES) },
    TAG_SET_PASSWORD => SetPassword { password: text(MAX_PASSWORD_BYTES) },
    TAG_LEAVE_ROOM => LeaveRoom,
    TAG_SET_OPTIONS => SetOptions { map: text(MAX_MAP_BYTES), mode: text(MAX_MODE_BYTES), joinable: bool },
    TAG_START_MATCH => StartMatch { map: text(MAX_MAP_BYTES), mode: text(MAX_MODE_BYTES) },
    TAG_END_MATCH => EndMatch { room_id: AdvertId, epoch: u32 },
    TAG_CLOSE_ROOM => CloseRoom,
    TAG_LIST_ROOMS => ListRooms { after: advert_cursor },
    TAG_HOST_WORLD_READY => HostWorldReady { room_id: AdvertId, epoch: u32, map: u64, weapons: u64, classes: u64 },
    TAG_MAP_LOADED => MapLoaded { epoch: u32, map: u64, weapons: u64, classes: u64 },
    TAG_BOOTSTRAP_APPLIED => BootstrapApplied { epoch: u32, bootstrap_id: u32, snapshot_seq: u32, connection: u64 },
    TAG_ENTER_MATCH => EnterMatch { member_id: MemberId, epoch: u32, bootstrap_id: u32, connection_id: u64, client_id: u32 },
    TAG_ADMISSION_FAILED => AdmissionFailed { member_id: MemberId, epoch: u32, reason: AdmissionFailure },
    TAG_VOTE_TO_SKIP => VoteToSkip,
}

fn validate_request(request: &RequestBody) -> Result<(), ProtocolError> {
    match request {
        RequestBody::CreateRoom { name, map, mode, max_players, .. } =>
            validate_advert(name, map, mode, *max_players),
        RequestBody::SetOptions { map, mode, .. } | RequestBody::StartMatch { map, mode } =>
            validate_map_mode(map, mode),
        _ => Ok(()),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlRequest {
    pub request_id: u64,
    pub body: RequestBody,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusResponse {
    pub protocol_version: u16,
    pub max_opaque_payload: u16,
    pub max_session_members: u8,
}

impl StatusResponse {
    pub const CURRENT: Self = Self {
        protocol_version: PROTOCOL_VERSION,
        max_opaque_payload: MAX_OPAQUE_PAYLOAD as u16,
        max_session_members: MAX_SESSION_MEMBERS,
    };
}

wire_enum! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    ServiceError, encode_service_error, decode_service_error, InvalidBody;
    1 => Malformed,
    2 => InvalidAdvert,
    3 => AdvertCapacity,
    4 => AlreadyHosting,
    5 => UnknownAdvert,
    7 => Full,
    8 => Locked,
    11 => NotHost,
    13 => NotMember,
    14 => MissingContent { requires: ContentFamilies, have: ContentFamilies },
    15 => IncorrectPassword,
}

impl fmt::Display for ServiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for ServiceError {}

wire_enum! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    ResponseBody, encode_response_body, decode_response_body, UnknownTag;
    TAG_STATUS => Status(StatusResponse),
    TAG_POPULATION => Population { players: u32 },
    TAG_CREATE_ROOM => RoomCreated { member_id: MemberId, view: RoomView },
    TAG_JOIN_ROOM => RoomJoined { member_id: MemberId, view: RoomView },
    TAG_LEAVE_ROOM => RoomLeft,
    TAG_SET_OPTIONS => RoomUpdated { view: RoomView },
    TAG_LIST_ROOMS => RoomList { generation: u64, next: advert_cursor, adverts: advert_list },
    TAG_HOST_WORLD_READY => Ack,
    TAG_ERROR => Error(ServiceError),
}

wire_unit_enum!(SessionCloseReason { 0 => HostLeft, 1 => LeaseExpired, 2 => Overload });

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ControlResponse {
    pub request_id: u64,
    pub body: ResponseBody,
}

wire_enum! {
    #[derive(Clone, Debug, PartialEq, Eq)]
    PeerEvent, encode_peer_event, decode_peer_event, UnknownTag;
    EVENT_HOST_WORLD_READY => HostWorldReady { epoch: u32, map: u64, weapons: u64, classes: u64 },
    EVENT_MAP_LOADED => MapLoaded { member_id: MemberId, epoch: u32, map: u64, weapons: u64, classes: u64 },
    EVENT_BOOTSTRAP_APPLIED => BootstrapApplied { member_id: MemberId, epoch: u32, bootstrap_id: u32, snapshot_seq: u32, connection: u64 },
    EVENT_ENTER_MATCH => EnterMatch { member_id: MemberId, epoch: u32, bootstrap_id: u32, connection_id: u64, client_id: u32 },
    EVENT_ADMISSION_FAILED => AdmissionFailed { member_id: MemberId, epoch: u32, reason: AdmissionFailure },
    EVENT_VOTE_TO_SKIP => VoteToSkip { member_id: MemberId },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ControlFrame {
    Relay(Vec<u8>),
    Hello(ControlHello),
    Request(ControlRequest),
    Response(ControlResponse),
    RoomView(RoomView),
    Closed {
        room_id: AdvertId,
        epoch: u32,
        reason: SessionCloseReason,
    },
    PeerEvent(PeerEvent),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelayDatagram<'a> {
    ClientToHost(&'a [u8]),
    HostToMember {
        member_id: MemberId,
        payload: &'a [u8],
    },
    ServiceToHost {
        member_id: MemberId,
        payload: &'a [u8],
    },
    ServiceToMember(&'a [u8]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    Truncated,
    BadMagic,
    VersionMismatch { ours: u16, theirs: u16 },
    UnknownTag(u8),
    LengthExceeded(usize),
    LengthMismatch { declared: usize, actual: usize },
    InvalidBody,
    InvalidUtf8,
    InvalidId,
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated => write!(f, "control message is truncated"),
            Self::BadMagic => write!(f, "control message has invalid magic"),
            Self::VersionMismatch { ours, theirs } => {
                write!(f, "protocol version ours={ours} theirs={theirs}")
            }
            Self::UnknownTag(tag) => write!(f, "unknown control tag {tag}"),
            Self::LengthExceeded(len) => write!(f, "control message length {len} exceeds limit"),
            Self::LengthMismatch { declared, actual } => {
                write!(f, "control body length declared={declared} actual={actual}")
            }
            Self::InvalidBody => write!(f, "control message body is invalid"),
            Self::InvalidUtf8 => write!(f, "control string is not UTF-8"),
            Self::InvalidId => write!(f, "invalid hexadecimal identifier"),
        }
    }
}

impl std::error::Error for ProtocolError {}

pub fn encode_stream_frame(frame: &ControlFrame) -> Result<Vec<u8>, ProtocolError> {
    let inner = encode_control_frame(frame)?;
    if inner.len() > MAX_CONTROL_BYTES {
        return Err(ProtocolError::LengthExceeded(inner.len()));
    }
    let mut out = Vec::with_capacity(STREAM_LEN_BYTES + inner.len());
    out.extend_from_slice(&(inner.len() as u32).to_be_bytes());
    out.extend_from_slice(&inner);
    Ok(out)
}

pub fn decode_stream_payload(inner: &[u8]) -> Result<ControlFrame, ProtocolError> {
    decode_control_frame(inner)
}

pub fn stream_frame_len(header: [u8; 4]) -> Result<usize, ProtocolError> {
    let len = u32::from_be_bytes(header) as usize;
    if len == 0 || len > MAX_CONTROL_BYTES {
        return Err(ProtocolError::LengthExceeded(len));
    }
    Ok(len)
}

pub fn encode_request(request: &ControlRequest) -> Result<Vec<u8>, ProtocolError> {
    let mut out = Writer::default();
    encode_request_body(&request.body, &mut out)?;
    encode_message(KIND_REQUEST, request.request_id, out.0)
}

pub fn encode_response(response: &ControlResponse) -> Result<Vec<u8>, ProtocolError> {
    let mut out = Writer::default();
    encode_response_body(&response.body, &mut out)?;
    encode_message(KIND_RESPONSE, response.request_id, out.0)
}

pub fn encode_control_frame(frame: &ControlFrame) -> Result<Vec<u8>, ProtocolError> {
    let mut out = Writer::default();
    let (kind, request_id) = match frame {
        ControlFrame::Relay(bytes) => {
            if bytes.len() > MAX_CONTROL_BYTES - HEADER_BYTES {
                return Err(ProtocolError::LengthExceeded(bytes.len()));
            }
            return encode_message(6, 0, bytes.clone());
        }
        ControlFrame::Request(request) => return encode_request(request),
        ControlFrame::Response(response) => return encode_response(response),
        ControlFrame::Hello(hello) => {
            encode_hello(hello, &mut out)?;
            (KIND_HELLO, 0)
        }
        ControlFrame::RoomView(view) => {
            encode_room_view(view, &mut out)?;
            (KIND_ROOM_VIEW, 0)
        }
        ControlFrame::Closed {
            room_id,
            epoch,
            reason,
        } => {
            out.bytes(&room_id.0);
            out.u32(*epoch);
            out.u8(reason.wire());
            (KIND_CLOSED, 0)
        }
        ControlFrame::PeerEvent(event) => {
            encode_peer_event(event, &mut out)?;
            (KIND_PEER_EVENT, 0)
        }
    };
    encode_message(kind, request_id, out.0)
}

pub fn decode_control_frame(bytes: &[u8]) -> Result<ControlFrame, ProtocolError> {
    let header = decode_header(bytes)?;
    if header.tag == 6 {
        return Ok(ControlFrame::Relay(header.body.to_vec()));
    }
    let mut body = Reader::new(header.body);
    let frame = match header.tag {
        KIND_HELLO => ControlFrame::Hello(decode_hello(&mut body)?),
        KIND_REQUEST => ControlFrame::Request(ControlRequest {
            request_id: header.request_id,
            body: decode_request_body(&mut body)?,
        }),
        KIND_RESPONSE => ControlFrame::Response(ControlResponse {
            request_id: header.request_id,
            body: decode_response_body(&mut body)?,
        }),
        KIND_ROOM_VIEW => ControlFrame::RoomView(decode_room_view(&mut body)?),
        KIND_CLOSED => ControlFrame::Closed {
            room_id: AdvertId(body.array()?),
            epoch: body.u32()?,
            reason: SessionCloseReason::from_wire(body.u8()?)?,
        },
        KIND_PEER_EVENT => ControlFrame::PeerEvent(decode_peer_event(&mut body)?),
        tag => return Err(ProtocolError::UnknownTag(tag)),
    };
    body.finish()?;
    Ok(frame)
}

fn write_advert_cursor(out: &mut Writer, cursor: Option<AdvertId>) {
    out.u8(u8::from(cursor.is_some()));
    if let Some(id) = cursor {
        out.bytes(&id.0);
    }
}

fn read_advert_cursor(input: &mut Reader<'_>) -> Result<Option<AdvertId>, ProtocolError> {
    if bool_byte(input.u8()?)? {
        Ok(Some(AdvertId(input.array()?)))
    } else {
        Ok(None)
    }
}

fn write_advert_list(out: &mut Writer, adverts: &[Advert]) -> Result<(), ProtocolError> {
    if adverts.len() > MAX_LIST_ADVERTS {
        return Err(ProtocolError::LengthExceeded(adverts.len()));
    }
    out.u16(adverts.len() as u16);
    for advert in adverts {
        encode_advert(advert, out)?;
    }
    Ok(())
}

fn read_advert_list(input: &mut Reader<'_>) -> Result<Vec<Advert>, ProtocolError> {
    let count = input.u16()? as usize;
    if count > MAX_LIST_ADVERTS {
        return Err(ProtocolError::LengthExceeded(count));
    }
    let mut adverts = Vec::with_capacity(count);
    for _ in 0..count {
        adverts.push(decode_advert(input)?);
    }
    Ok(adverts)
}

fn write_room_members(
    members: &[MemberId],
    member_names: &std::collections::HashMap<MemberId, String>,
    out: &mut Writer,
) -> Result<(), ProtocolError> {
    out.u8(members.len() as u8);
    for member in members {
        out.bytes(&member.0);
        out.string(
            member_names.get(member).map_or("Player", String::as_str),
            MAX_PLAYER_NAME_BYTES,
        )?;
    }
    Ok(())
}

fn read_room_members(
    input: &mut Reader<'_>,
) -> Result<(Vec<MemberId>, std::collections::HashMap<MemberId, String>), ProtocolError> {
    let count = input.u8()? as usize;
    if count > MAX_SESSION_MEMBERS as usize {
        return Err(ProtocolError::LengthExceeded(count));
    }
    let mut members = Vec::with_capacity(count);
    let mut member_names = std::collections::HashMap::new();
    for _ in 0..count {
        let member = MemberId(input.array()?);
        members.push(member);
        member_names.insert(member, input.string(MAX_PLAYER_NAME_BYTES)?);
    }
    Ok((members, member_names))
}

macro_rules! wire_record {
    ($ty:ident, $encode:ident, $decode:ident;
        $($field:ident: $codec:ident $(($arg:expr))?),* $(,)?
        $(; ($ef1:ident, $ef2:ident): $ewrite:ident / $eread:ident)?
    ) => {
        fn $encode(value: &$ty, out: &mut Writer) -> Result<(), ProtocolError> {
            $(wire_record!(@write out, value.$field, $codec $(($arg))?);)*
            $($ewrite(&value.$ef1, &value.$ef2, out)?;)?
            Ok(())
        }

        fn $decode(input: &mut Reader<'_>) -> Result<$ty, ProtocolError> {
            $(let $field = wire_record!(@read input, $codec $(($arg))?);)*
            $(let ($ef1, $ef2) = $eread(input)?;)?
            Ok($ty {
                $($field,)*
                $($ef1, $ef2,)?
            })
        }
    };
    (@write $out:ident, $value:expr, string($limit:expr)) => { $out.string(&$value, $limit)? };
    (@read $input:ident, string($limit:expr)) => { $input.string($limit)? };
    (@write $out:ident, $value:expr, flag) => { $out.u8(u8::from($value)) };
    (@read $input:ident, flag) => { bool_byte($input.u8()?)? };
    (@write $out:ident, $value:expr, id($ctor:expr)) => { $out.bytes(&$value.0) };
    (@read $input:ident, id($ctor:expr)) => { $ctor($input.array()?) };
    (@write $out:ident, $value:expr, families) => { $value.write($out) };
    (@read $input:ident, families) => { ContentFamilies::read($input)? };
    (@write $out:ident, $value:expr, tagged($decode:expr)) => { $out.u8($value.wire()) };
    (@read $input:ident, tagged($decode:expr)) => { $decode($input.u8()?)? };
    (@write $out:ident, $value:expr, $codec:ident) => { $out.$codec($value) };
    (@read $input:ident, $codec:ident) => { $input.$codec()? };
}

wire_record!(Advert, encode_advert, decode_advert;
    id: id(AdvertId),
    name: string(MAX_ADVERT_NAME_BYTES),
    map: string(MAX_MAP_BYTES),
    mode: string(MAX_MODE_BYTES),
    players: u8,
    max_players: u8,
    locked: flag,
    in_match: flag,
    requires: families,
    available: families,
    password_protected: flag,
    generation: u64,
);

wire_record!(ControlHello, encode_hello, decode_hello;
    protocol_version: u16,
    game_protocol: u32,
    role: tagged(EndpointRole::from_wire),
    build: string(MAX_BUILD_BYTES),
    player_name: string(MAX_PLAYER_NAME_BYTES),
);

wire_record!(StatusResponse, encode_status, decode_status;
    protocol_version: u16,
    max_opaque_payload: u16,
    max_session_members: u8,
);

wire_record!(RoomView, encode_room_view_fields, decode_room_view;
    room_id: id(AdvertId),
    host: id(MemberId),
    revision: u64,
    epoch: u32,
    phase: tagged(RoomPhase::from_wire),
    joinable: flag,
    max_players: u8,
    requires: families,
    available: families,
    password_protected: flag,
    name: string(MAX_ADVERT_NAME_BYTES),
    map: string(MAX_MAP_BYTES),
    mode: string(MAX_MODE_BYTES);
    (members, member_names): write_room_members / read_room_members
);

fn encode_room_view(view: &RoomView, out: &mut Writer) -> Result<(), ProtocolError> {
    if view.members.len() > MAX_SESSION_MEMBERS as usize {
        return Err(ProtocolError::LengthExceeded(view.members.len()));
    }
    validate_advert(&view.name, &view.map, &view.mode, view.max_players)?;
    encode_room_view_fields(view, out)
}

impl ResponseBody {
    /// Advertisements must be in ascending ID order, strictly after the request cursor.
    pub fn room_list_page(
        generation: u64,
        adverts: impl IntoIterator<Item = Advert>,
    ) -> Result<Self, ProtocolError> {
        let mut page = Self::RoomList {
            generation,
            adverts: Vec::new(),
            next: Some(AdvertId::default()),
        };
        let mut empty = Writer::default();
        encode_response_body(&page, &mut empty)?;
        let mut size = HEADER_BYTES + empty.0.len();
        let Self::RoomList {
            adverts: entries,
            next,
            ..
        } = &mut page
        else {
            unreachable!();
        };
        for advert in adverts {
            let mut encoded = Writer::default();
            encode_advert(&advert, &mut encoded)?;
            if entries.len() == MAX_LIST_ADVERTS || size + encoded.0.len() > MAX_CONTROL_BYTES {
                *next = Some(
                    entries
                        .last()
                        .ok_or(ProtocolError::LengthExceeded(size + encoded.0.len()))?
                        .id,
                );
                return Ok(page);
            }
            size += encoded.0.len();
            entries.push(advert);
        }
        *next = None;
        Ok(page)
    }
}

pub fn encode_relay(datagram: RelayDatagram<'_>) -> Result<Vec<u8>, ProtocolError> {
    encode_relay_bounded(datagram, MAX_OPAQUE_PAYLOAD)
}

pub fn encode_relay_stream(datagram: RelayDatagram<'_>) -> Result<Vec<u8>, ProtocolError> {
    encode_relay_bounded(datagram, MAX_BOOTSTRAP_PAYLOAD)
}

fn encode_relay_bounded(
    datagram: RelayDatagram<'_>,
    max_payload: usize,
) -> Result<Vec<u8>, ProtocolError> {
    let (tag, member, payload) = match datagram {
        RelayDatagram::ClientToHost(payload) => (1, None, payload),
        RelayDatagram::HostToMember { member_id, payload } => (2, Some(member_id), payload),
        RelayDatagram::ServiceToHost { member_id, payload } => (3, Some(member_id), payload),
        RelayDatagram::ServiceToMember(payload) => (4, None, payload),
    };
    if payload.len() > max_payload {
        return Err(ProtocolError::LengthExceeded(payload.len()));
    }
    let mut out = Vec::with_capacity(2 + member.map_or(0, |_| 16) + payload.len());
    out.push(PROTOCOL_VERSION as u8);
    out.push(tag);
    if let Some(member) = member {
        out.extend_from_slice(&member.0);
    }
    out.extend_from_slice(payload);
    Ok(out)
}

pub fn decode_relay(bytes: &[u8]) -> Result<RelayDatagram<'_>, ProtocolError> {
    decode_relay_bounded(bytes, MAX_OPAQUE_PAYLOAD)
}

pub fn decode_relay_stream(bytes: &[u8]) -> Result<RelayDatagram<'_>, ProtocolError> {
    decode_relay_bounded(bytes, MAX_BOOTSTRAP_PAYLOAD)
}

fn decode_relay_bounded(
    bytes: &[u8],
    max_payload: usize,
) -> Result<RelayDatagram<'_>, ProtocolError> {
    if bytes.len() < 2 {
        return Err(ProtocolError::Truncated);
    }
    if bytes[0] != PROTOCOL_VERSION as u8 {
        return Err(ProtocolError::VersionMismatch {
            ours: PROTOCOL_VERSION,
            theirs: bytes[0] as u16,
        });
    }
    let (member, payload) = if matches!(bytes[1], 2 | 3) {
        if bytes.len() < 18 {
            return Err(ProtocolError::Truncated);
        }
        (
            Some(MemberId(bytes[2..18].try_into().expect("length checked"))),
            &bytes[18..],
        )
    } else {
        (None, &bytes[2..])
    };
    if payload.len() > max_payload {
        return Err(ProtocolError::LengthExceeded(payload.len()));
    }
    match (bytes[1], member) {
        (1, None) => Ok(RelayDatagram::ClientToHost(payload)),
        (2, Some(member_id)) => Ok(RelayDatagram::HostToMember { member_id, payload }),
        (3, Some(member_id)) => Ok(RelayDatagram::ServiceToHost { member_id, payload }),
        (4, None) => Ok(RelayDatagram::ServiceToMember(payload)),
        (tag, _) => Err(ProtocolError::UnknownTag(tag)),
    }
}

fn validate_advert(
    name: &str,
    map: &str,
    mode: &str,
    max_players: u8,
) -> Result<(), ProtocolError> {
    if name.is_empty()
        || name.len() > MAX_ADVERT_NAME_BYTES
        || map.is_empty()
        || map.len() > MAX_MAP_BYTES
        || mode.is_empty()
        || mode.len() > MAX_MODE_BYTES
        || !(2..=MAX_SESSION_MEMBERS).contains(&max_players)
    {
        return Err(ProtocolError::InvalidBody);
    }
    Ok(())
}

fn validate_map_mode(map: &str, mode: &str) -> Result<(), ProtocolError> {
    if map.is_empty() || map.len() > MAX_MAP_BYTES || mode.is_empty() || mode.len() > MAX_MODE_BYTES
    {
        return Err(ProtocolError::InvalidBody);
    }
    Ok(())
}

fn bool_byte(value: u8) -> Result<bool, ProtocolError> {
    match value {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(ProtocolError::InvalidBody),
    }
}

fn encode_message(tag: u8, request_id: u64, body: Vec<u8>) -> Result<Vec<u8>, ProtocolError> {
    if HEADER_BYTES + body.len() > MAX_CONTROL_BYTES || body.len() > u16::MAX as usize {
        return Err(ProtocolError::LengthExceeded(body.len()));
    }
    let mut bytes = Vec::with_capacity(HEADER_BYTES + body.len());
    bytes.extend_from_slice(&MAGIC);
    bytes.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
    bytes.push(tag);
    bytes.extend_from_slice(&request_id.to_be_bytes());
    bytes.extend_from_slice(&(body.len() as u16).to_be_bytes());
    bytes.extend_from_slice(&body);
    Ok(bytes)
}

struct Header<'a> {
    tag: u8,
    request_id: u64,
    body: &'a [u8],
}

fn decode_header(bytes: &[u8]) -> Result<Header<'_>, ProtocolError> {
    if bytes.len() > MAX_CONTROL_BYTES {
        return Err(ProtocolError::LengthExceeded(bytes.len()));
    }
    if bytes.len() < HEADER_BYTES {
        return Err(ProtocolError::Truncated);
    }
    if bytes[..4] != MAGIC {
        return Err(ProtocolError::BadMagic);
    }
    let version = u16::from_be_bytes([bytes[4], bytes[5]]);
    if version != PROTOCOL_VERSION {
        return Err(ProtocolError::VersionMismatch {
            ours: PROTOCOL_VERSION,
            theirs: version,
        });
    }
    let declared = u16::from_be_bytes([bytes[15], bytes[16]]) as usize;
    let body = &bytes[HEADER_BYTES..];
    if body.len() != declared {
        return Err(ProtocolError::LengthMismatch {
            declared,
            actual: body.len(),
        });
    }
    Ok(Header {
        tag: bytes[6],
        request_id: u64::from_be_bytes(bytes[7..15].try_into().expect("header length checked")),
        body,
    })
}

#[derive(Default)]
struct Writer(Vec<u8>);

impl Writer {
    fn bytes(&mut self, value: &[u8]) {
        self.0.extend_from_slice(value);
    }

    fn u8(&mut self, value: u8) {
        self.0.push(value);
    }

    fn u16(&mut self, value: u16) {
        self.bytes(&value.to_be_bytes());
    }

    fn u32(&mut self, value: u32) {
        self.bytes(&value.to_be_bytes());
    }

    fn u64(&mut self, value: u64) {
        self.bytes(&value.to_be_bytes());
    }

    fn string(&mut self, value: &str, max: usize) -> Result<(), ProtocolError> {
        if value.len() > max || value.len() > u8::MAX as usize {
            return Err(ProtocolError::LengthExceeded(value.len()));
        }
        self.u8(value.len() as u8);
        self.bytes(value.as_bytes());
        Ok(())
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    cursor: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, cursor: 0 }
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtocolError> {
        let end = self
            .cursor
            .checked_add(n)
            .filter(|end| *end <= self.bytes.len())
            .ok_or(ProtocolError::Truncated)?;
        let bytes = &self.bytes[self.cursor..end];
        self.cursor = end;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N], ProtocolError> {
        self.take(N)?
            .try_into()
            .map_err(|_| ProtocolError::Truncated)
    }

    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, ProtocolError> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    fn u32(&mut self) -> Result<u32, ProtocolError> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    fn u64(&mut self) -> Result<u64, ProtocolError> {
        Ok(u64::from_be_bytes(self.array()?))
    }

    fn string(&mut self, max: usize) -> Result<String, ProtocolError> {
        let len = self.u8()? as usize;
        if len > max {
            return Err(ProtocolError::LengthExceeded(len));
        }
        let value =
            core::str::from_utf8(self.take(len)?).map_err(|_| ProtocolError::InvalidUtf8)?;
        Ok(value.to_owned())
    }

    fn finish(self) -> Result<(), ProtocolError> {
        if self.cursor == self.bytes.len() {
            Ok(())
        } else {
            Err(ProtocolError::InvalidBody)
        }
    }
}
