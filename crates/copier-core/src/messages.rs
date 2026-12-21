//! Maps Rust message types to their Open API payload type ids and classifies
//! incoming server messages.

use prost::Message;

use crate::error::{Error, Result};
use crate::proto::{self, ProtoMessage, ProtoOaPayloadType as Pt, ProtoPayloadType as CommonPt};

/// A protobuf message that can be sent to or received from the Open API.
pub trait OaMessage: Message + Default + Send + 'static {
    /// The `payloadType` id used in the `ProtoMessage` envelope.
    const PAYLOAD_TYPE: u32;
}

macro_rules! oa_messages {
    ($($msg:ident => $pt:expr),* $(,)?) => {
        $(impl OaMessage for proto::$msg {
            const PAYLOAD_TYPE: u32 = $pt as u32;
        })*
    };
}

oa_messages! {
    ProtoErrorRes => CommonPt::ErrorRes,
    ProtoHeartbeatEvent => CommonPt::HeartbeatEvent,
    ProtoOaApplicationAuthReq => Pt::ProtoOaApplicationAuthReq,
    ProtoOaApplicationAuthRes => Pt::ProtoOaApplicationAuthRes,
    ProtoOaAccountAuthReq => Pt::ProtoOaAccountAuthReq,
    ProtoOaAccountAuthRes => Pt::ProtoOaAccountAuthRes,
    ProtoOaVersionReq => Pt::ProtoOaVersionReq,
    ProtoOaVersionRes => Pt::ProtoOaVersionRes,
    ProtoOaNewOrderReq => Pt::ProtoOaNewOrderReq,
    ProtoOaTrailingSlChangedEvent => Pt::ProtoOaTrailingSlChangedEvent,
    ProtoOaCancelOrderReq => Pt::ProtoOaCancelOrderReq,
    ProtoOaAmendOrderReq => Pt::ProtoOaAmendOrderReq,
    ProtoOaAmendPositionSltpReq => Pt::ProtoOaAmendPositionSltpReq,
    ProtoOaClosePositionReq => Pt::ProtoOaClosePositionReq,
    ProtoOaAssetListReq => Pt::ProtoOaAssetListReq,
    ProtoOaAssetListRes => Pt::ProtoOaAssetListRes,
    ProtoOaSymbolsListReq => Pt::ProtoOaSymbolsListReq,
    ProtoOaSymbolsListRes => Pt::ProtoOaSymbolsListRes,
    ProtoOaSymbolByIdReq => Pt::ProtoOaSymbolByIdReq,
    ProtoOaSymbolByIdRes => Pt::ProtoOaSymbolByIdRes,
    ProtoOaSymbolChangedEvent => Pt::ProtoOaSymbolChangedEvent,
    ProtoOaTraderReq => Pt::ProtoOaTraderReq,
    ProtoOaTraderRes => Pt::ProtoOaTraderRes,
    ProtoOaTraderUpdatedEvent => Pt::ProtoOaTraderUpdateEvent,
    ProtoOaReconcileReq => Pt::ProtoOaReconcileReq,
    ProtoOaReconcileRes => Pt::ProtoOaReconcileRes,
    ProtoOaExecutionEvent => Pt::ProtoOaExecutionEvent,
    ProtoOaSubscribeSpotsReq => Pt::ProtoOaSubscribeSpotsReq,
    ProtoOaSubscribeSpotsRes => Pt::ProtoOaSubscribeSpotsRes,
    ProtoOaUnsubscribeSpotsReq => Pt::ProtoOaUnsubscribeSpotsReq,
    ProtoOaUnsubscribeSpotsRes => Pt::ProtoOaUnsubscribeSpotsRes,
    ProtoOaSpotEvent => Pt::ProtoOaSpotEvent,
    ProtoOaOrderErrorEvent => Pt::ProtoOaOrderErrorEvent,
    ProtoOaDealListReq => Pt::ProtoOaDealListReq,
    ProtoOaDealListRes => Pt::ProtoOaDealListRes,
    ProtoOaCashFlowHistoryListReq => Pt::ProtoOaCashFlowHistoryListReq,
    ProtoOaCashFlowHistoryListRes => Pt::ProtoOaCashFlowHistoryListRes,
    ProtoOaMarginChangedEvent => Pt::ProtoOaMarginChangedEvent,
    ProtoOaErrorRes => Pt::ProtoOaErrorRes,
    ProtoOaAccountsTokenInvalidatedEvent => Pt::ProtoOaAccountsTokenInvalidatedEvent,
    ProtoOaClientDisconnectEvent => Pt::ProtoOaClientDisconnectEvent,
    ProtoOaGetAccountListByAccessTokenReq => Pt::ProtoOaGetAccountsByAccessTokenReq,
    ProtoOaGetAccountListByAccessTokenRes => Pt::ProtoOaGetAccountsByAccessTokenRes,
    ProtoOaAccountLogoutReq => Pt::ProtoOaAccountLogoutReq,
    ProtoOaAccountLogoutRes => Pt::ProtoOaAccountLogoutRes,
    ProtoOaAccountDisconnectEvent => Pt::ProtoOaAccountDisconnectEvent,
    ProtoOaRefreshTokenReq => Pt::ProtoOaRefreshTokenReq,
    ProtoOaRefreshTokenRes => Pt::ProtoOaRefreshTokenRes,
    ProtoOaGetPositionUnrealizedPnLReq => Pt::ProtoOaGetPositionUnrealizedPnlReq,
    ProtoOaGetPositionUnrealizedPnLRes => Pt::ProtoOaGetPositionUnrealizedPnlRes,
    ProtoOaGetTickDataReq => Pt::ProtoOaGetTickdataReq,
    ProtoOaGetTickDataRes => Pt::ProtoOaGetTickdataRes,
    ProtoOaDealListByPositionIdReq => Pt::ProtoOaDealListByPositionIdReq,
    ProtoOaDealListByPositionIdRes => Pt::ProtoOaDealListByPositionIdRes,
    ProtoOAv1SubscribeExecutionEventsReq => Pt::ProtoOaV1SubscribeExecutionEventsReq,
    ProtoOAv1SubscribeExecutionEventsRes => Pt::ProtoOaV1SubscribeExecutionEventsRes,
}

/// Wraps a message in the `ProtoMessage` envelope.
pub fn envelope<M: OaMessage>(msg: &M, client_msg_id: Option<String>) -> ProtoMessage {
    ProtoMessage {
        payload_type: M::PAYLOAD_TYPE,
        payload: Some(msg.encode_to_vec()),
        client_msg_id,
    }
}

/// Decodes the payload of an envelope as `M`, checking the payload type first.
pub fn decode<M: OaMessage>(env: &ProtoMessage) -> Result<M> {
    if env.payload_type != M::PAYLOAD_TYPE {
        return Err(Error::UnexpectedResponse { expected: M::PAYLOAD_TYPE, got: env.payload_type });
    }
    Ok(M::decode(env.payload.as_deref().unwrap_or_default())?)
}

/// If the envelope carries an error (`ProtoOAErrorRes`, `ProtoErrorRes` or
/// `ProtoOAOrderErrorEvent`), converts it into an [`Error`].
pub fn as_error(env: &ProtoMessage) -> Option<Error> {
    let payload = env.payload.as_deref().unwrap_or_default();
    match env.payload_type {
        p if p == proto::ProtoOaErrorRes::PAYLOAD_TYPE => {
            let e = proto::ProtoOaErrorRes::decode(payload).ok()?;
            Some(Error::Server {
                code: e.error_code,
                description: e.description.unwrap_or_default(),
                account_id: e.ctid_trader_account_id,
                retry_after: e.retry_after,
            })
        }
        p if p == proto::ProtoErrorRes::PAYLOAD_TYPE => {
            let e = proto::ProtoErrorRes::decode(payload).ok()?;
            Some(Error::Server {
                code: e.error_code,
                description: e.description.unwrap_or_default(),
                account_id: None,
                retry_after: None,
            })
        }
        p if p == proto::ProtoOaOrderErrorEvent::PAYLOAD_TYPE => {
            let e = proto::ProtoOaOrderErrorEvent::decode(payload).ok()?;
            Some(Error::Order {
                code: e.error_code,
                description: e.description.unwrap_or_default(),
                account_id: e.ctid_trader_account_id,
                order_id: e.order_id,
                position_id: e.position_id,
            })
        }
        _ => None,
    }
}

/// An unsolicited message pushed by the server, or a local connection notice.
#[derive(Debug, Clone)]
pub enum ServerEvent {
    /// Boxed: execution events are much larger than every other variant.
    Execution(Box<proto::ProtoOaExecutionEvent>),
    OrderError(proto::ProtoOaOrderErrorEvent),
    TrailingSlChanged(proto::ProtoOaTrailingSlChangedEvent),
    TraderUpdated(proto::ProtoOaTraderUpdatedEvent),
    Spot(proto::ProtoOaSpotEvent),
    MarginChanged(proto::ProtoOaMarginChangedEvent),
    SymbolChanged(proto::ProtoOaSymbolChangedEvent),
    AccountsTokenInvalidated(proto::ProtoOaAccountsTokenInvalidatedEvent),
    AccountDisconnected(proto::ProtoOaAccountDisconnectEvent),
    ClientDisconnected(proto::ProtoOaClientDisconnectEvent),
    /// Generated locally when the TCP/TLS connection ends. Not sent by the server.
    ConnectionLost { reason: String },
}

impl ServerEvent {
    /// Classifies an incoming envelope. Returns `None` for responses and heartbeats.
    pub fn from_envelope(env: &ProtoMessage) -> Result<Option<Self>> {
        fn d<M: OaMessage>(env: &ProtoMessage) -> Result<M> {
            decode(env)
        }
        let event = match env.payload_type {
            p if p == proto::ProtoOaExecutionEvent::PAYLOAD_TYPE => Self::Execution(Box::new(d(env)?)),
            p if p == proto::ProtoOaOrderErrorEvent::PAYLOAD_TYPE => Self::OrderError(d(env)?),
            p if p == proto::ProtoOaTrailingSlChangedEvent::PAYLOAD_TYPE => Self::TrailingSlChanged(d(env)?),
            p if p == proto::ProtoOaTraderUpdatedEvent::PAYLOAD_TYPE => Self::TraderUpdated(d(env)?),
            p if p == proto::ProtoOaSpotEvent::PAYLOAD_TYPE => Self::Spot(d(env)?),
            p if p == proto::ProtoOaMarginChangedEvent::PAYLOAD_TYPE => Self::MarginChanged(d(env)?),
            p if p == proto::ProtoOaSymbolChangedEvent::PAYLOAD_TYPE => Self::SymbolChanged(d(env)?),
            p if p == proto::ProtoOaAccountsTokenInvalidatedEvent::PAYLOAD_TYPE => {
                Self::AccountsTokenInvalidated(d(env)?)
            }
            p if p == proto::ProtoOaAccountDisconnectEvent::PAYLOAD_TYPE => Self::AccountDisconnected(d(env)?),
            p if p == proto::ProtoOaClientDisconnectEvent::PAYLOAD_TYPE => Self::ClientDisconnected(d(env)?),
            _ => return Ok(None),
        };
        Ok(Some(event))
    }

    /// The trading account the event belongs to, if any.
    pub fn account_id(&self) -> Option<i64> {
        match self {
            Self::Execution(e) => Some(e.ctid_trader_account_id),
            Self::OrderError(e) => Some(e.ctid_trader_account_id),
            Self::TrailingSlChanged(e) => Some(e.ctid_trader_account_id),
            Self::TraderUpdated(e) => Some(e.ctid_trader_account_id),
            Self::Spot(e) => Some(e.ctid_trader_account_id),
            Self::MarginChanged(e) => Some(e.ctid_trader_account_id),
            Self::SymbolChanged(e) => Some(e.ctid_trader_account_id),
            Self::AccountDisconnected(e) => Some(e.ctid_trader_account_id),
            Self::AccountsTokenInvalidated(_) | Self::ClientDisconnected(_) | Self::ConnectionLost { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_types_match_protocol_ids() {
        assert_eq!(proto::ProtoHeartbeatEvent::PAYLOAD_TYPE, 51);
        assert_eq!(proto::ProtoOaApplicationAuthReq::PAYLOAD_TYPE, 2100);
        assert_eq!(proto::ProtoOaExecutionEvent::PAYLOAD_TYPE, 2126);
        assert_eq!(proto::ProtoOaErrorRes::PAYLOAD_TYPE, 2142);
        assert_eq!(proto::ProtoOaGetAccountListByAccessTokenReq::PAYLOAD_TYPE, 2149);
        assert_eq!(proto::ProtoOAv1SubscribeExecutionEventsReq::PAYLOAD_TYPE, 2194);
    }

    #[test]
    fn envelope_roundtrip() {
        let req = proto::ProtoOaTraderReq { ctid_trader_account_id: 42, ..Default::default() };
        let env = envelope(&req, Some("c1".into()));
        assert_eq!(env.payload_type, 2121);
        let back: proto::ProtoOaTraderReq = decode(&env).unwrap();
        assert_eq!(back.ctid_trader_account_id, 42);
    }

    #[test]
    fn decode_rejects_wrong_payload_type() {
        let env = envelope(&proto::ProtoOaVersionReq::default(), None);
        let err = decode::<proto::ProtoOaTraderRes>(&env).unwrap_err();
        assert!(matches!(err, Error::UnexpectedResponse { expected: 2122, got: 2104 }));
    }

    #[test]
    fn error_responses_are_converted() {
        let env = envelope(
            &proto::ProtoOaErrorRes {
                error_code: "CH_CLIENT_AUTH_FAILURE".into(),
                description: Some("bad secret".into()),
                ..Default::default()
            },
            None,
        );
        match as_error(&env) {
            Some(Error::Server { code, description, .. }) => {
                assert_eq!(code, "CH_CLIENT_AUTH_FAILURE");
                assert_eq!(description, "bad secret");
            }
            other => panic!("unexpected: {other:?}"),
        }

        let env = envelope(
            &proto::ProtoOaOrderErrorEvent {
                ctid_trader_account_id: 7,
                error_code: "NOT_ENOUGH_MONEY".into(),
                position_id: Some(99),
                ..Default::default()
            },
            None,
        );
        assert!(matches!(as_error(&env), Some(Error::Order { account_id: 7, position_id: Some(99), .. })));
        assert!(as_error(&envelope(&proto::ProtoOaVersionRes::default(), None)).is_none());
    }

    #[test]
    fn classifies_events_and_ignores_responses() {
        let exec = proto::ProtoOaExecutionEvent { ctid_trader_account_id: 5, execution_type: 3, ..Default::default() };
        let ev = ServerEvent::from_envelope(&envelope(&exec, None)).unwrap().unwrap();
        assert!(matches!(ev, ServerEvent::Execution(_)));
        assert_eq!(ev.account_id(), Some(5));

        let res = envelope(&proto::ProtoOaVersionRes { version: "1".into(), ..Default::default() }, None);
        assert!(ServerEvent::from_envelope(&res).unwrap().is_none());
    }
}
