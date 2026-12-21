//! Drives `Client` against an in-memory mock of the Open API server.

use std::time::Duration;

use copier_core::codec::OpenApiCodec;
use copier_core::messages::{OaMessage, decode, envelope};
use copier_core::proto::{self, ProtoMessage};
use copier_core::{Client, ClientConfig, Error, EventReceiver, ServerEvent};
use futures_util::{SinkExt, StreamExt};
use tokio::io::DuplexStream;
use tokio_util::codec::Framed;

type Server = Framed<DuplexStream, OpenApiCodec>;

fn setup(config: ClientConfig) -> (Client, EventReceiver, Server) {
    let (client_io, server_io) = tokio::io::duplex(1 << 20);
    let (client, events) = Client::from_stream(client_io, config);
    (client, events, Framed::new(server_io, OpenApiCodec::default()))
}

fn quiet_config() -> ClientConfig {
    // Long heartbeat so tests that don't care about it never see one.
    ClientConfig { heartbeat_interval: Duration::from_secs(3600), ..Default::default() }
}

/// Next non-heartbeat frame sent by the client.
async fn next_request(server: &mut Server) -> ProtoMessage {
    loop {
        let msg = server.next().await.expect("client closed").expect("decode");
        if msg.payload_type != proto::ProtoHeartbeatEvent::PAYLOAD_TYPE {
            return msg;
        }
    }
}

async fn reply<M: OaMessage>(server: &mut Server, to: &ProtoMessage, msg: &M) {
    server.send(envelope(msg, to.client_msg_id.clone())).await.unwrap();
}

#[tokio::test]
async fn request_gets_matching_response() {
    let (client, _events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let req = next_request(&mut server).await;
        assert_eq!(req.payload_type, proto::ProtoOaVersionReq::PAYLOAD_TYPE);
        assert!(req.client_msg_id.is_some(), "requests carry a clientMsgId");
        reply(&mut server, &req, &proto::ProtoOaVersionRes { version: "93".into(), ..Default::default() }).await;
        server
    });
    assert_eq!(client.version().await.unwrap(), "93");
    srv.await.unwrap();
}

#[tokio::test]
async fn concurrent_requests_answered_out_of_order() {
    let (client, _events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let first = next_request(&mut server).await;
        let second = next_request(&mut server).await;
        // Answer in reverse order; each response echoes the account id it was asked for.
        for req in [&second, &first] {
            let asked: proto::ProtoOaTraderReq = decode(req).unwrap();
            let trader = proto::ProtoOaTrader {
                ctid_trader_account_id: asked.ctid_trader_account_id,
                balance: asked.ctid_trader_account_id * 100,
                ..Default::default()
            };
            reply(&mut server, req, &proto::ProtoOaTraderRes {
                ctid_trader_account_id: asked.ctid_trader_account_id,
                trader,
                ..Default::default()
            })
            .await;
        }
        server
    });
    let (a, b) = tokio::join!(client.trader(1), client.trader(2));
    assert_eq!(a.unwrap().balance, 100);
    assert_eq!(b.unwrap().balance, 200);
    srv.await.unwrap();
}

#[tokio::test]
async fn server_errors_become_errors() {
    let (client, _events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let req = next_request(&mut server).await;
        reply(&mut server, &req, &proto::ProtoOaErrorRes {
            error_code: "CH_CLIENT_AUTH_FAILURE".into(),
            description: Some("Client authentication failure".into()),
            ..Default::default()
        })
        .await;
        server
    });
    let creds = copier_core::AppCredentials {
        client_id: "id".into(),
        client_secret: "bad".into(),
        redirect_uri: "http://localhost:8765/callback".into(),
    };
    match client.authorize_application(&creds).await {
        Err(Error::Server { code, .. }) => assert_eq!(code, "CH_CLIENT_AUTH_FAILURE"),
        other => panic!("expected server error, got {other:?}"),
    }
    srv.await.unwrap();
}

#[tokio::test]
async fn execution_event_answers_request_and_reaches_event_stream() {
    let (client, mut events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let req = next_request(&mut server).await;
        assert_eq!(req.payload_type, proto::ProtoOaNewOrderReq::PAYLOAD_TYPE);
        let accepted = proto::ProtoOaExecutionEvent {
            ctid_trader_account_id: 11,
            execution_type: proto::ProtoOaExecutionType::OrderAccepted as i32,
            ..Default::default()
        };
        reply(&mut server, &req, &accepted).await;
        // The fill arrives later without a clientMsgId.
        let filled = proto::ProtoOaExecutionEvent {
            ctid_trader_account_id: 11,
            execution_type: proto::ProtoOaExecutionType::OrderFilled as i32,
            ..Default::default()
        };
        server.send(envelope(&filled, None)).await.unwrap();
        server
    });

    let order = proto::ProtoOaNewOrderReq { ctid_trader_account_id: 11, symbol_id: 1, volume: 100_000, ..Default::default() };
    let res: proto::ProtoOaExecutionEvent = client.request(order).await.unwrap();
    assert_eq!(res.execution_type(), proto::ProtoOaExecutionType::OrderAccepted);

    for expected in [proto::ProtoOaExecutionType::OrderAccepted, proto::ProtoOaExecutionType::OrderFilled] {
        match events.recv().await.unwrap() {
            ServerEvent::Execution(e) => assert_eq!(e.execution_type(), expected),
            other => panic!("unexpected event {other:?}"),
        }
    }
    srv.await.unwrap();
}

#[tokio::test]
async fn order_error_is_returned_and_forwarded() {
    let (client, mut events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let req = next_request(&mut server).await;
        reply(&mut server, &req, &proto::ProtoOaOrderErrorEvent {
            ctid_trader_account_id: 11,
            error_code: "NOT_ENOUGH_MONEY".into(),
            description: Some("Not enough money".into()),
            ..Default::default()
        })
        .await;
        server
    });
    let order = proto::ProtoOaNewOrderReq { ctid_trader_account_id: 11, ..Default::default() };
    let err = client.request::<_, proto::ProtoOaExecutionEvent>(order).await.unwrap_err();
    assert!(matches!(err, Error::Order { ref code, account_id: 11, .. } if code == "NOT_ENOUGH_MONEY"), "{err:?}");
    assert!(matches!(events.recv().await.unwrap(), ServerEvent::OrderError(_)));
    srv.await.unwrap();
}

#[tokio::test]
async fn unsolicited_events_are_forwarded_and_heartbeats_are_not() {
    let (_client, mut events, mut server) = setup(quiet_config());
    server.send(envelope(&proto::ProtoHeartbeatEvent::default(), None)).await.unwrap();
    let spot = proto::ProtoOaSpotEvent { ctid_trader_account_id: 3, symbol_id: 1, bid: Some(110_000), ..Default::default() };
    server.send(envelope(&spot, None)).await.unwrap();
    match events.recv().await.unwrap() {
        ServerEvent::Spot(s) => assert_eq!(s.bid, Some(110_000)),
        other => panic!("heartbeat must not be forwarded; got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn sends_heartbeats_when_idle() {
    let config = ClientConfig { heartbeat_interval: Duration::from_secs(10), ..Default::default() };
    let (_client, _events, mut server) = setup(config);
    let start = tokio::time::Instant::now();
    let msg = server.next().await.unwrap().unwrap();
    assert_eq!(msg.payload_type, proto::ProtoHeartbeatEvent::PAYLOAD_TYPE);
    assert!(start.elapsed() >= Duration::from_secs(10));
}

#[tokio::test(start_paused = true)]
async fn request_times_out() {
    let config = ClientConfig { request_timeout: Duration::from_secs(5), ..quiet_config() };
    let (client, _events, _server) = setup(config);
    assert!(matches!(client.version().await, Err(Error::Timeout(_))));
}

#[tokio::test]
async fn disconnect_fails_pending_requests_and_notifies() {
    let (client, mut events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let _req = next_request(&mut server).await;
        drop(server); // server goes away without answering
    });
    assert!(matches!(client.version().await, Err(Error::ConnectionClosed)));
    srv.await.unwrap();
    assert!(matches!(events.recv().await.unwrap(), ServerEvent::ConnectionLost { .. }));
    assert!(client.is_closed());
    assert!(matches!(client.version().await, Err(Error::ConnectionClosed)));
}

#[tokio::test]
async fn subscribes_to_extended_execution_events() {
    let (client, _events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        let req = next_request(&mut server).await;
        let sub: proto::ProtoOAv1SubscribeExecutionEventsReq = decode(&req).unwrap();
        assert!(sub.execution_types.contains(&(proto::ProtoOaExecutionType::BreakEvenTriggered as i32)));
        assert!(sub.execution_types.contains(&(proto::ProtoOaExecutionType::OrderFilled as i32)));
        reply(&mut server, &req, &proto::ProtoOAv1SubscribeExecutionEventsRes {
            ctid_trader_account_id: sub.ctid_trader_account_id,
            ..Default::default()
        })
        .await;
        server
    });
    client.subscribe_all_execution_events(77).await.unwrap();
    srv.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn rate_limited_requests_are_retried_after_the_given_wait() {
    let (client, _events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        for _ in 0..2 {
            let req = next_request(&mut server).await;
            reply(&mut server, &req, &proto::ProtoOaErrorRes {
                error_code: "BLOCKED_PAYLOAD_TYPE".into(),
                description: Some("You are being rate limited".into()),
                retry_after: Some(1),
                ..Default::default()
            })
            .await;
        }
        let req = next_request(&mut server).await;
        reply(&mut server, &req, &proto::ProtoOaVersionRes { version: "93".into(), ..Default::default() }).await;
        server
    });
    let started = tokio::time::Instant::now();
    assert_eq!(client.version().await.unwrap(), "93");
    assert!(started.elapsed() >= Duration::from_secs(2), "waited as asked before each retry");
    srv.await.unwrap();
}

#[tokio::test(start_paused = true)]
async fn rate_limit_gives_up_after_three_retries() {
    let (client, _events, mut server) = setup(quiet_config());
    let srv = tokio::spawn(async move {
        for _ in 0..4 {
            let req = next_request(&mut server).await;
            reply(&mut server, &req, &proto::ProtoOaErrorRes { error_code: "BLOCKED_PAYLOAD_TYPE".into(), retry_after: Some(1), ..Default::default() }).await;
        }
        server
    });
    assert!(matches!(client.version().await, Err(Error::Server { ref code, .. }) if code == "BLOCKED_PAYLOAD_TYPE"));
    srv.await.unwrap();
}
