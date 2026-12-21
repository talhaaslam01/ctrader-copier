//! End-to-end engine tests against a scripted mock of the Open API server.
//! Nothing here touches the network; "live mode" only ever talks to the mock.

use std::collections::HashMap;
use std::time::Duration;

use copier_core::codec::OpenApiCodec;
use copier_core::copy::SlTpMode;
use copier_core::engine::settings::FollowerSettings;
use copier_core::engine::{Engine, EngineEvent, EngineSetup, EngineSnapshot, FollowerAccount, HistoryEvent, Mode, runner};
use copier_core::messages::{OaMessage, decode, envelope};
use copier_core::proto::{self, ProtoMessage, ProtoOaExecutionType as Exec, ProtoOaOrderType, ProtoOaPositionStatus};
use copier_core::{Client, ClientConfig, EventReceiver};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_util::codec::Framed;

const MASTER: i64 = 1;
const FOLLOWER: i64 = 2;
const LOT: i64 = 10_000_000;

/// Account state the mock reports; tests change it to simulate offline activity.
#[derive(Default)]
struct MockState {
    positions: HashMap<i64, Vec<proto::ProtoOaPosition>>,
    orders: HashMap<i64, Vec<proto::ProtoOaOrder>>,
    /// Latest tick price returned by the tick-data request.
    price: Option<f64>,
    /// Balance and unrealized P/L per account, in cents (default 100,000.00 and 0).
    balances: HashMap<i64, i64>,
    pnl: HashMap<i64, i64>,
    /// First deposit per account, in cents (default 100,000.00); made at REGISTERED_MS.
    deposits: HashMap<i64, i64>,
    /// Leave balance (trader) requests unanswered, like a stalled connection.
    stall_trader: bool,
}

/// When the mock accounts were registered (their first deposit).
const REGISTERED_MS: i64 = 1_000;

struct Mock {
    push: mpsc::UnboundedSender<ProtoMessage>,
    trading: mpsc::UnboundedReceiver<ProtoMessage>,
    state: std::sync::Arc<std::sync::Mutex<MockState>>,
}

fn eurusd() -> proto::ProtoOaSymbol {
    proto::ProtoOaSymbol {
        symbol_id: 1,
        digits: 5,
        pip_position: 4,
        lot_size: Some(LOT),
        min_volume: Some(100_000),
        max_volume: Some(5_000_000_000),
        step_volume: Some(100_000),
        ..Default::default()
    }
}

/// Answers read-only requests, records trading requests, and lets the test push events.
fn spawn_mock(reconcile: HashMap<i64, Vec<proto::ProtoOaPosition>>, reject_orders: bool) -> (Client, EventReceiver, Mock) {
    let state = std::sync::Arc::new(std::sync::Mutex::new(MockState { positions: reconcile, ..Default::default() }));
    spawn_mock_with_state(state, reject_orders)
}

/// Same, but sharing account state with other mock connections (reconnect tests).
fn spawn_mock_with_state(state: std::sync::Arc<std::sync::Mutex<MockState>>, reject_orders: bool) -> (Client, EventReceiver, Mock) {
    let (client_io, server_io) = tokio::io::duplex(1 << 20);
    let config = ClientConfig { heartbeat_interval: Duration::from_secs(3600), ..Default::default() };
    let (client, events) = Client::from_stream(client_io, config);
    let mut server = Framed::new(server_io, OpenApiCodec::default());
    let (push_tx, mut push_rx) = mpsc::unbounded_channel::<ProtoMessage>();
    let (trading_tx, trading_rx) = mpsc::unbounded_channel();
    let shared = state.clone();

    tokio::spawn(async move {
        loop {
            let req = tokio::select! {
                msg = server.next() => match msg { Some(Ok(m)) => m, _ => break },
                push = push_rx.recv() => match push {
                    Some(p) => { server.send(p).await.unwrap(); continue }
                    None => break,
                },
            };
            let id = req.client_msg_id.clone();
            let reply = |msg: ProtoMessage| ProtoMessage { client_msg_id: id.clone(), ..msg };
            let pt = req.payload_type;
            let response = if pt == proto::ProtoOaSymbolsListReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaSymbolsListReq = decode(&req).unwrap();
                envelope(&proto::ProtoOaSymbolsListRes {
                    ctid_trader_account_id: r.ctid_trader_account_id,
                    symbol: vec![proto::ProtoOaLightSymbol { symbol_id: 1, symbol_name: Some("EURUSD".into()), ..Default::default() }],
                    ..Default::default()
                }, None)
            } else if pt == proto::ProtoOaSymbolByIdReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaSymbolByIdReq = decode(&req).unwrap();
                envelope(&proto::ProtoOaSymbolByIdRes { ctid_trader_account_id: r.ctid_trader_account_id, symbol: vec![eurusd()], ..Default::default() }, None)
            } else if pt == proto::ProtoOaReconcileReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaReconcileReq = decode(&req).unwrap();
                let st = shared.lock().unwrap();
                envelope(&proto::ProtoOaReconcileRes {
                    ctid_trader_account_id: r.ctid_trader_account_id,
                    position: st.positions.get(&r.ctid_trader_account_id).cloned().unwrap_or_default(),
                    order: st.orders.get(&r.ctid_trader_account_id).cloned().unwrap_or_default(),
                    ..Default::default()
                }, None)
            } else if pt == proto::ProtoOaTraderReq::PAYLOAD_TYPE {
                if shared.lock().unwrap().stall_trader {
                    continue;
                }
                let r: proto::ProtoOaTraderReq = decode(&req).unwrap();
                let balance = shared.lock().unwrap().balances.get(&r.ctid_trader_account_id).copied().unwrap_or(10_000_000);
                envelope(&proto::ProtoOaTraderRes {
                    ctid_trader_account_id: r.ctid_trader_account_id,
                    trader: proto::ProtoOaTrader {
                        ctid_trader_account_id: r.ctid_trader_account_id,
                        balance,
                        money_digits: Some(2),
                        deposit_asset_id: 1,
                        registration_timestamp: Some(REGISTERED_MS),
                        ..Default::default()
                    },
                    ..Default::default()
                }, None)
            } else if pt == proto::ProtoOaGetPositionUnrealizedPnLReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaGetPositionUnrealizedPnLReq = decode(&req).unwrap();
                let pnl = shared.lock().unwrap().pnl.get(&r.ctid_trader_account_id).copied().unwrap_or(0);
                envelope(&proto::ProtoOaGetPositionUnrealizedPnLRes {
                    ctid_trader_account_id: r.ctid_trader_account_id,
                    position_unrealized_pn_l: vec![proto::ProtoOaPositionUnrealizedPnL { position_id: 1, gross_unrealized_pn_l: pnl, net_unrealized_pn_l: pnl }],
                    money_digits: 2,
                    ..Default::default()
                }, None)
            } else if pt == proto::ProtoOaDealListReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaDealListReq = decode(&req).unwrap();
                envelope(&proto::ProtoOaDealListRes { ctid_trader_account_id: r.ctid_trader_account_id, has_more: false, ..Default::default() }, None)
            } else if pt == proto::ProtoOaCashFlowHistoryListReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaCashFlowHistoryListReq = decode(&req).unwrap();
                let deposit = shared.lock().unwrap().deposits.get(&r.ctid_trader_account_id).copied().unwrap_or(10_000_000);
                let first = proto::ProtoOaDepositWithdraw {
                    operation_type: proto::ProtoOaChangeBalanceType::BalanceDeposit as i32,
                    balance: deposit,
                    delta: deposit,
                    change_balance_timestamp: REGISTERED_MS,
                    balance_version: Some(1),
                    money_digits: Some(2),
                    ..Default::default()
                };
                let in_window = (r.from_timestamp..r.to_timestamp).contains(&REGISTERED_MS);
                envelope(&proto::ProtoOaCashFlowHistoryListRes { ctid_trader_account_id: r.ctid_trader_account_id, deposit_withdraw: in_window.then_some(first).into_iter().collect(), ..Default::default() }, None)
            } else if pt == proto::ProtoOaGetTickDataReq::PAYLOAD_TYPE {
                let r: proto::ProtoOaGetTickDataReq = decode(&req).unwrap();
                let price = shared.lock().unwrap().price;
                envelope(&proto::ProtoOaGetTickDataRes {
                    ctid_trader_account_id: r.ctid_trader_account_id,
                    tick_data: price.map(|p| proto::ProtoOaTickData { timestamp: 1, tick: (p * 100_000.0).round() as i64 }).into_iter().collect(),
                    has_more: false,
                    ..Default::default()
                }, None)
            } else if [
                proto::ProtoOaNewOrderReq::PAYLOAD_TYPE,
                proto::ProtoOaClosePositionReq::PAYLOAD_TYPE,
                proto::ProtoOaAmendPositionSltpReq::PAYLOAD_TYPE,
                proto::ProtoOaCancelOrderReq::PAYLOAD_TYPE,
                proto::ProtoOaAmendOrderReq::PAYLOAD_TYPE,
            ]
            .contains(&pt)
            {
                trading_tx.send(req.clone()).unwrap();
                if reject_orders {
                    envelope(&proto::ProtoOaOrderErrorEvent {
                        ctid_trader_account_id: FOLLOWER,
                        error_code: "NOT_ENOUGH_MONEY".into(),
                        description: Some("Not enough money".into()),
                        ..Default::default()
                    }, None)
                } else {
                    envelope(&proto::ProtoOaExecutionEvent {
                        ctid_trader_account_id: FOLLOWER,
                        execution_type: Exec::OrderAccepted as i32,
                        ..Default::default()
                    }, None)
                }
            } else if pt == proto::ProtoHeartbeatEvent::PAYLOAD_TYPE {
                continue;
            } else {
                envelope(&proto::ProtoOaErrorRes { error_code: "UNSUPPORTED_MESSAGE".into(), ..Default::default() }, None)
            };
            server.send(reply(response)).await.unwrap();
        }
    });
    (client, events, Mock { push: push_tx, trading: trading_rx, state })
}

fn position(id: i64, volume: i64, entry: f64, sl: Option<f64>, tp: Option<f64>, label: Option<&str>) -> proto::ProtoOaPosition {
    proto::ProtoOaPosition {
        position_id: id,
        trade_data: proto::ProtoOaTradeData {
            symbol_id: 1,
            volume,
            trade_side: proto::ProtoOaTradeSide::Buy as i32,
            label: label.map(Into::into),
            ..Default::default()
        },
        position_status: ProtoOaPositionStatus::PositionStatusOpen as i32,
        price: Some(entry),
        stop_loss: sl,
        take_profit: tp,
        ..Default::default()
    }
}

fn closed(mut p: proto::ProtoOaPosition) -> proto::ProtoOaPosition {
    p.position_status = ProtoOaPositionStatus::PositionStatusClosed as i32;
    p
}

fn exec_event(account: i64, exec: Exec, pos: proto::ProtoOaPosition, order: Option<(ProtoOaOrderType, bool)>, deal: Option<(f64, i64)>) -> ProtoMessage {
    envelope(
        &proto::ProtoOaExecutionEvent {
            ctid_trader_account_id: account,
            execution_type: exec as i32,
            position: Some(pos),
            order: order.map(|(t, closing)| proto::ProtoOaOrder { order_type: t as i32, closing_order: Some(closing), ..Default::default() }),
            deal: deal.map(|(price, time)| proto::ProtoOaDeal { execution_price: Some(price), execution_timestamp: time, ..Default::default() }),
            ..Default::default()
        },
        None,
    )
}

fn setup(mode: Mode, client: &Client, settings: FollowerSettings) -> EngineSetup {
    EngineSetup {
        mode,
        master_account_id: MASTER,
        master_login: 5_100_001,
        followers: vec![FollowerAccount { account_id: FOLLOWER, login: 5_100_002, settings }],
        clients: HashMap::from([(MASTER, client.clone()), (FOLLOWER, client.clone())]),
    }
}

/// Feeds every event that arrives within a short quiet period to the engine.
async fn settle(engine: &mut Engine, events: &mut EventReceiver) {
    while let Ok(Some(ev)) = tokio::time::timeout(Duration::from_millis(150), events.recv()).await {
        engine.handle(ev).await.unwrap();
    }
}

fn drain(out: &mut mpsc::UnboundedReceiver<EngineEvent>) -> Vec<EngineEvent> {
    let mut v = Vec::new();
    while let Ok(e) = out.try_recv() {
        v.push(e);
    }
    v
}

fn actions(events: &[EngineEvent]) -> Vec<(Mode, String)> {
    events
        .iter()
        .filter_map(|e| match e {
            EngineEvent::Action { mode, description, .. } => Some((*mode, description.clone())),
            _ => None,
        })
        .collect()
}

async fn next_trading(mock: &mut Mock) -> ProtoMessage {
    tokio::time::timeout(Duration::from_secs(2), mock.trading.recv()).await.expect("expected a trading request").unwrap()
}

#[tokio::test]
async fn dry_run_never_sends_trading_requests() {
    // Master already has #50; the follower holds a real copy of it (#900).
    let reconcile = HashMap::from([
        (MASTER, vec![position(50, LOT, 1.1, Some(1.098), None, None)]),
        (FOLLOWER, vec![position(900, LOT, 1.1, Some(1.098), None, Some("cpy:50"))]),
    ]);
    let (client, mut events, mut mock) = spawn_mock(reconcile, false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    assert_eq!(engine.mode(), Mode::DryRun);
    let started = drain(&mut out);
    assert!(matches!(started[0], EngineEvent::Started { mode: Mode::DryRun, master_positions: 1, linked_positions: 1, .. }), "{started:?}");

    // New master trade, partial close, then the pre-existing position closes.
    let open = position(100, LOT, 1.1, Some(1.098), Some(1.105), None);
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, open.clone(), Some((ProtoOaOrderType::Market, false)), Some((1.1, 1_000)))).unwrap();
    let mut reduced = open.clone();
    reduced.trade_data.volume = 4_000_000;
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, reduced, Some((ProtoOaOrderType::Market, true)), None)).unwrap();
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, closed(position(50, LOT, 1.1, None, None, None)), Some((ProtoOaOrderType::StopLossTakeProfit, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;

    let acts = actions(&drain(&mut out));
    assert_eq!(acts.len(), 3, "{acts:?}");
    assert!(acts.iter().all(|(m, _)| *m == Mode::DryRun));
    assert!(acts[0].1.starts_with("OPEN BUY 1.00 lots EURUSD (copy of master #100), only within 3.0 pips of 1.1, SL 20.0 pips, TP 50.0 pips"), "{}", acts[0].1);
    assert!(acts[1].1.starts_with("CLOSE 0.60 lots (partial) of position sim#1"), "{}", acts[1].1);
    assert!(acts[2].1.starts_with("CLOSE 1.00 lots of position #900"), "{}", acts[2].1);

    assert!(mock.trading.try_recv().is_err(), "dry-run must not send any trading request");
}

#[tokio::test]
async fn live_mode_sends_orders_amends_and_closes() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let mut settings = FollowerSettings::new(5_100_002);
    settings.multiplier = 0.5;
    settings.sl_tp_mode = SlTpMode::Absolute;
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, settings), out_tx).await.unwrap();

    // 1. Master opens → market-range copy for half the size with relative SL/TP.
    let open = position(100, LOT, 1.1, Some(1.098), Some(1.105), None);
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, open.clone(), Some((ProtoOaOrderType::Market, false)), Some((1.1, 1_000)))).unwrap();
    settle(&mut engine, &mut events).await;
    let req: proto::ProtoOaNewOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!(req.ctid_trader_account_id, FOLLOWER);
    assert_eq!(req.order_type(), ProtoOaOrderType::MarketRange);
    assert_eq!(req.volume, LOT / 2);
    assert_eq!((req.base_slippage_price, req.slippage_in_points), (Some(1.1), Some(30)));
    assert_eq!((req.relative_stop_loss, req.relative_take_profit), (Some(200), Some(500)));
    assert_eq!(req.label.as_deref(), Some("cpy:100"));

    // 2. Follower fills 1.5 pips worse → absolute mode snaps SL/TP to the master's prices.
    let fpos = position(555, LOT / 2, 1.10015, Some(1.09815), Some(1.10515), Some("cpy:100"));
    mock.push.send(exec_event(FOLLOWER, Exec::OrderFilled, fpos.clone(), Some((ProtoOaOrderType::MarketRange, false)), Some((1.10015, 1_180)))).unwrap();
    settle(&mut engine, &mut events).await;
    let amend: proto::ProtoOaAmendPositionSltpReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((amend.position_id, amend.stop_loss, amend.take_profit), (555, Some(1.098), Some(1.105)));
    let evs = drain(&mut out);
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::FollowerFilled { position_id: 555, latency_ms: Some(180), .. })), "{evs:?}");
    assert!(actions(&evs).iter().all(|(m, _)| *m == Mode::Live));

    // The amendment lands on the follower.
    let mut fpos = position(555, LOT / 2, 1.10015, Some(1.098), Some(1.105), Some("cpy:100"));
    mock.push.send(exec_event(FOLLOWER, Exec::OrderReplaced, fpos.clone(), None, None)).unwrap();
    settle(&mut engine, &mut events).await;

    // 3. Master closes half manually → follower closes half of its 0.50 lots.
    let mut half = open.clone();
    half.trade_data.volume = LOT / 2;
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, half, Some((ProtoOaOrderType::Market, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let close: proto::ProtoOaClosePositionReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((close.ctid_trader_account_id, close.position_id, close.volume), (FOLLOWER, 555, LOT / 4));

    fpos.trade_data.volume = LOT / 4;
    mock.push.send(exec_event(FOLLOWER, Exec::OrderFilled, fpos, Some((ProtoOaOrderType::Market, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;

    // 4. Master SL hit → follower's remaining 0.25 lots closed.
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, closed(open), Some((ProtoOaOrderType::StopLossTakeProfit, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let close: proto::ProtoOaClosePositionReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((close.position_id, close.volume), (555, LOT / 4));

    assert!(mock.trading.try_recv().is_err(), "no unexpected extra requests");
}

#[tokio::test]
async fn dry_run_copy_takes_its_own_tp_level_when_the_masters_fills() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    drain(&mut out);

    // Master BUY 1.00 with a TP level for half at 1.102 and the final TP at 1.105.
    let mut open = position(100, LOT, 1.1, Some(1.098), Some(1.105), None);
    open.advanced_take_profit = vec![proto::ProtoOAv1AdvancedTakeProfit { take_profit: Some(1.102), volume: LOT / 2, relative_take_profit: None }];
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, open.clone(), Some((ProtoOaOrderType::Market, false)), Some((1.1, 1_000)))).unwrap();
    // The level fills: SL/TP-type closing order, half left, no levels left.
    let mut half = open.clone();
    half.trade_data.volume = LOT / 2;
    half.advanced_take_profit.clear();
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, half, Some((ProtoOaOrderType::StopLossTakeProfit, true)), None)).unwrap();
    // The final TP closes the rest.
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, closed(open), Some((ProtoOaOrderType::StopLossTakeProfit, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;

    let acts = actions(&drain(&mut out));
    assert!(acts[0].1.starts_with("OPEN BUY 1.00 lots EURUSD (copy of master #100)") && acts[0].1.contains("1 TP level(s)"), "{acts:?}");
    assert!(acts[1].1.starts_with("FILL 0.50 lots of position sim#1 at its own TP level 1.102 (0.50 lots left"), "{acts:?}");
    assert!(acts[2].1.starts_with("CLOSE 0.50 lots of position sim#1"), "only what is left: {acts:?}");
    assert_eq!(acts.len(), 3, "{acts:?}");
    assert!(mock.trading.try_recv().is_err(), "dry-run sends nothing");
}

fn history(events: &[EngineEvent]) -> Vec<HistoryEvent> {
    events.iter().filter_map(|e| if let EngineEvent::History { record } = e { Some(record.clone()) } else { None }).collect()
}

#[tokio::test]
async fn live_copies_are_recorded_with_slippage_latency_and_pnl() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    drain(&mut out);

    // Master BUY 1.00 @ 1.1; the copy fills 1.5 pips worse, 180 ms later.
    let open = position(100, LOT, 1.1, None, None, None);
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, open.clone(), Some((ProtoOaOrderType::Market, false)), Some((1.1, 1_000)))).unwrap();
    settle(&mut engine, &mut events).await;
    let _order = next_trading(&mut mock).await;
    let copy = position(555, LOT, 1.10015, None, None, Some("cpy:100"));
    mock.push.send(exec_event(FOLLOWER, Exec::OrderFilled, copy.clone(), Some((ProtoOaOrderType::MarketRange, false)), Some((1.10015, 1_180)))).unwrap();
    settle(&mut engine, &mut events).await;
    match history(&drain(&mut out)).as_slice() {
        [HistoryEvent::CopyOpened { mode: Mode::Live, follower_login: 5_100_002, follower_position_id: 555, master_position_id: 100, lots, master_price, fill_price, slippage_pips, latency_ms, time_ms, .. }] => {
            assert_eq!((*lots, *master_price, *fill_price, *latency_ms, *time_ms), (1.0, Some(1.1), Some(1.10015), Some(180), 1_180));
            assert!((slippage_pips.unwrap() - 1.5).abs() < 1e-9, "{slippage_pips:?}");
        }
        other => panic!("{other:?}"),
    }

    // The copy closes in two steps; each closing deal carries its realized P/L.
    let close_deal = |volume: i64, gross: i64, time: i64| proto::ProtoOaDeal {
        execution_price: Some(1.102),
        execution_timestamp: time,
        close_position_detail: Some(proto::ProtoOaClosePositionDetail { gross_profit: gross, commission: -150, swap: 0, closed_volume: Some(volume), money_digits: Some(2), ..Default::default() }),
        ..Default::default()
    };
    let mut half = copy.clone();
    half.trade_data.volume = LOT / 2;
    let ev = proto::ProtoOaExecutionEvent {
        ctid_trader_account_id: FOLLOWER,
        execution_type: Exec::OrderFilled as i32,
        position: Some(half),
        order: Some(proto::ProtoOaOrder { order_type: ProtoOaOrderType::Market as i32, closing_order: Some(true), ..Default::default() }),
        deal: Some(close_deal(LOT / 2, 9_250, 2_000)),
        ..Default::default()
    };
    mock.push.send(envelope(&ev, None)).unwrap();
    let mut gone = copy;
    (gone.trade_data.volume, gone.position_status) = (0, ProtoOaPositionStatus::PositionStatusCreated as i32);
    let ev = proto::ProtoOaExecutionEvent { position: Some(gone), deal: Some(close_deal(LOT / 2, 10_000, 3_000)), ..ev };
    mock.push.send(envelope(&ev, None)).unwrap();
    settle(&mut engine, &mut events).await;
    match history(&drain(&mut out)).as_slice() {
        [HistoryEvent::CopyClosed { lots: l1, pnl: p1, full: false, .. }, HistoryEvent::CopyClosed { lots: l2, pnl: p2, full: true, time_ms: 3_000, .. }] => {
            assert_eq!((*l1, *p1, *l2, *p2), (0.5, Some(91.0), 0.5, Some(98.5)));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn missed_copies_are_recorded() {
    let mut settings = FollowerSettings::new(5_100_002);
    settings.symbols = Some(vec!["XAUUSD".into()]);
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, settings), out_tx).await.unwrap();
    drain(&mut out);
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(200, LOT, 1.1, None, None, None), Some((ProtoOaOrderType::Market, false)), Some((1.1, 4_000)))).unwrap();
    settle(&mut engine, &mut events).await;
    match history(&drain(&mut out)).as_slice() {
        [HistoryEvent::CopySkipped { mode: Mode::Live, follower_login: 5_100_002, master_position_id: 200, symbol, reason, .. }] => {
            assert_eq!(symbol.as_deref(), Some("EURUSD"));
            assert!(reason.contains("symbol list"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    assert!(mock.trading.try_recv().is_err(), "nothing sent");
}

#[tokio::test]
async fn dry_run_copies_are_recorded_as_simulated() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    drain(&mut out);
    let open = position(100, LOT, 1.1, None, None, None);
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, open.clone(), Some((ProtoOaOrderType::Market, false)), Some((1.1, 1_000)))).unwrap();
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, closed(open), Some((ProtoOaOrderType::Market, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;
    match history(&drain(&mut out)).as_slice() {
        [
            HistoryEvent::CopyOpened { mode: Mode::DryRun, follower_position_id: -1, slippage_pips: None, latency_ms: None, fill_price: Some(_), .. },
            HistoryEvent::CopyClosed { mode: Mode::DryRun, follower_position_id: -1, pnl: None, full: true, .. },
        ] => {}
        other => panic!("{other:?}"),
    }
    assert!(mock.trading.try_recv().is_err());
}

#[tokio::test]
async fn live_copy_of_a_market_order_carries_its_sl_tp_from_the_start() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();

    // Real FTMO sequence: the fill carries the SL/TP only as distances on the order…
    let fill = proto::ProtoOaExecutionEvent {
        ctid_trader_account_id: MASTER,
        execution_type: Exec::OrderFilled as i32,
        position: Some(position(100, LOT, 1.1, None, None, None)),
        order: Some(proto::ProtoOaOrder {
            order_type: ProtoOaOrderType::Market as i32,
            closing_order: Some(false),
            relative_stop_loss: Some(200),
            relative_take_profit: Some(500),
            ..Default::default()
        }),
        deal: Some(proto::ProtoOaDeal { execution_price: Some(1.1), execution_timestamp: 1_000, ..Default::default() }),
        ..Default::default()
    };
    mock.push.send(envelope(&fill, None)).unwrap();
    settle(&mut engine, &mut events).await;
    let req: proto::ProtoOaNewOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((req.relative_stop_loss, req.relative_take_profit), (Some(200), Some(500)), "the copy is protected from its fill");

    // …then a server order sets them on the position: nothing to amend.
    let protected = position(100, LOT, 1.1, Some(1.098), Some(1.105), None);
    mock.push.send(exec_event(MASTER, Exec::OrderAccepted, protected, Some((ProtoOaOrderType::StopLossTakeProfit, true)), None)).unwrap();
    settle(&mut engine, &mut events).await;
    // The copy fills 1 pip worse with SL/TP at the same distances: no amend either.
    let copy = position(555, LOT, 1.1001, Some(1.0981), Some(1.1051), Some("cpy:100"));
    mock.push.send(exec_event(FOLLOWER, Exec::OrderFilled, copy, Some((ProtoOaOrderType::MarketRange, false)), Some((1.1001, 1_150)))).unwrap();
    settle(&mut engine, &mut events).await;
    assert!(mock.trading.try_recv().is_err(), "no follow-up amendment needed");
}

#[tokio::test]
async fn live_mode_reports_rejected_orders() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), true);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();

    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(100, LOT, 1.1, None, None, None), None, Some((1.1, 1)))).unwrap();
    settle(&mut engine, &mut events).await;
    let _ = next_trading(&mut mock).await;
    let evs = drain(&mut out);
    assert!(
        evs.iter().any(|e| matches!(e, EngineEvent::ActionFailed { login: 5_100_002, error, .. } if error.contains("NOT_ENOUGH_MONEY"))),
        "{evs:?}"
    );
}

#[tokio::test]
async fn small_copies_are_skipped_with_a_reason() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let mut settings = FollowerSettings::new(5_100_002);
    settings.multiplier = 0.001;
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, settings), out_tx).await.unwrap();

    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(100, LOT, 1.1, None, None, None), None, Some((1.1, 1)))).unwrap();
    settle(&mut engine, &mut events).await;
    let evs = drain(&mut out);
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Notice { message, .. } if message.contains("below the minimum"))), "{evs:?}");
    assert!(mock.trading.try_recv().is_err());
}

#[tokio::test]
async fn connection_loss_stops_the_engine() {
    let (client, mut events, mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    drop(mock); // server task ends when the push channel closes
    let ev = tokio::time::timeout(Duration::from_secs(2), events.recv()).await.unwrap().unwrap();
    assert!(engine.handle(ev).await.is_err());
}

#[tokio::test]
async fn runner_publishes_snapshots_and_stops_cleanly() {
    let (client, events, mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let (snap_tx, mut snaps) = tokio::sync::watch::channel(EngineSnapshot::default());
    let handle = runner::spawn(engine, events, Some(snap_tx));

    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(100, LOT, 1.1, Some(1.098), None, None), None, Some((1.1, 1)))).unwrap();
    let snap = tokio::time::timeout(Duration::from_secs(2), snaps.wait_for(|s| !s.master.is_empty()))
        .await
        .unwrap()
        .unwrap()
        .clone();
    assert_eq!(snap.mode, Mode::DryRun);
    assert_eq!(snap.master[0].position_id, 100);
    assert_eq!(snap.master[0].symbol, "EURUSD");
    assert_eq!(snap.master[0].lots, 1.0);
    assert_eq!(snap.followers.len(), 1);
    assert!(snap.followers[0].simulated);
    assert_eq!(snap.followers[0].copied_from, Some(100));
    assert_eq!(snap.followers[0].login, 5_100_002);

    handle.stop();
    tokio::time::timeout(Duration::from_secs(2), handle.join()).await.unwrap().unwrap();
    assert!(mock.trading.is_empty(), "dry-run");
}

#[tokio::test]
async fn run_until_stops_on_signal_and_reports_connection_loss() {
    // Clean stop when the signal fires.
    let (client, events, _mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let result = runner::spawn(engine, events, None).run_until(tokio::time::sleep(Duration::from_millis(50))).await;
    assert!(result.is_ok());

    // Engine ends by itself with an error when the server goes away.
    let (client, events, mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    drop(mock);
    let result = tokio::time::timeout(Duration::from_secs(2), runner::spawn(engine, events, None).run_until(std::future::pending()))
        .await
        .unwrap();
    assert!(result.is_err());
}

fn limit_order(order_id: i64, pos: i64, price: f64, status: proto::ProtoOaOrderStatus, label: Option<&str>) -> proto::ProtoOaOrder {
    proto::ProtoOaOrder {
        order_id,
        trade_data: proto::ProtoOaTradeData {
            symbol_id: 1,
            volume: LOT,
            trade_side: proto::ProtoOaTradeSide::Buy as i32,
            label: label.map(Into::into),
            ..Default::default()
        },
        order_type: ProtoOaOrderType::Limit as i32,
        order_status: status as i32,
        limit_price: Some(price),
        stop_loss: Some(price - 0.002),
        take_profit: Some(price + 0.005),
        position_id: Some(pos),
        ..Default::default()
    }
}

fn order_event(account: i64, exec: Exec, order: proto::ProtoOaOrder, pos: Option<proto::ProtoOaPosition>) -> ProtoMessage {
    envelope(
        &proto::ProtoOaExecutionEvent {
            ctid_trader_account_id: account,
            execution_type: exec as i32,
            order: Some(order),
            position: pos,
            deal: Some(proto::ProtoOaDeal { execution_price: Some(1.095), execution_timestamp: 5_000, ..Default::default() }),
            ..Default::default()
        },
        None,
    )
}

use proto::ProtoOaOrderStatus as St;

#[tokio::test]
async fn dry_run_pending_order_lifecycle_sends_nothing() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();

    mock.push.send(order_event(MASTER, Exec::OrderAccepted, limit_order(7, 100, 1.095, St::OrderStatusAccepted, None), None)).unwrap();
    mock.push.send(order_event(MASTER, Exec::OrderReplaced, limit_order(7, 100, 1.094, St::OrderStatusAccepted, None), None)).unwrap();
    // The order fills: the order is reported filled and the position opens.
    mock.push
        .send(order_event(MASTER, Exec::OrderFilled, limit_order(7, 100, 1.094, St::OrderStatusFilled, None), Some(position(100, LOT, 1.094, Some(1.092), Some(1.099), None))))
        .unwrap();
    settle(&mut engine, &mut events).await;

    let acts = actions(&drain(&mut out));
    assert_eq!(acts.len(), 3, "{acts:?}");
    assert!(acts.iter().all(|(m, _)| *m == Mode::DryRun));
    assert!(acts[0].1.starts_with("PLACE LIMIT BUY 1.00 lots EURUSD @ 1.095"), "{}", acts[0].1);
    assert!(acts[1].1.starts_with("MODIFY order sim#1 LIMIT BUY 1.00 lots EURUSD @ 1.094"), "{}", acts[1].1);
    assert!(acts[2].1.starts_with("FILL pending copy as position sim#2"), "{}", acts[2].1);
    assert!(!acts.iter().any(|(_, d)| d.starts_with("OPEN")), "no market copy for a filled pending order");
    assert!(mock.trading.try_recv().is_err(), "dry-run must not send any trading request");
    let snap = engine.snapshot();
    assert!(snap.master_orders.is_empty() && snap.follower_orders.is_empty(), "filled orders are gone");
    assert_eq!(snap.followers[0].copied_from, Some(100));
}

#[tokio::test]
async fn snapshot_lists_pending_orders_and_their_copies() {
    let (client, mut events, mock) = spawn_mock(HashMap::new(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    mock.push.send(order_event(MASTER, Exec::OrderAccepted, limit_order(7, 100, 1.095, St::OrderStatusAccepted, None), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let snap = engine.snapshot();
    assert_eq!(snap.master_orders.len(), 1);
    assert_eq!((snap.master_orders[0].order_id, snap.master_orders[0].position_id), (7, Some(100)));
    assert_eq!(snap.follower_orders.len(), 1);
    let copy = &snap.follower_orders[0];
    assert!(copy.simulated);
    assert_eq!((copy.login, copy.position_id, copy.lots, copy.price), (5_100_002, Some(100), 1.0, 1.095));
    let json = serde_json::to_value(&snap).unwrap();
    assert_eq!(json["masterOrders"][0]["kind"], "limit");
}

#[tokio::test]
async fn live_pending_orders_are_placed_modified_and_cancelled() {
    let (client, mut events, mut mock) = spawn_mock(HashMap::new(), false);
    let mut settings = FollowerSettings::new(5_100_002);
    settings.sl_tp_mode = SlTpMode::Absolute;
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, settings), out_tx).await.unwrap();

    mock.push.send(order_event(MASTER, Exec::OrderAccepted, limit_order(7, 100, 1.095, St::OrderStatusAccepted, None), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let req: proto::ProtoOaNewOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((req.order_type(), req.limit_price, req.volume), (ProtoOaOrderType::Limit, Some(1.095), LOT));
    assert_eq!((req.stop_loss, req.take_profit), (Some(1.093), Some(1.1)));
    assert_eq!(req.label.as_deref(), Some("cpy:100"));

    // The follower's order is accepted as #555.
    mock.push.send(order_event(FOLLOWER, Exec::OrderAccepted, limit_order(555, 9000, 1.095, St::OrderStatusAccepted, Some("cpy:100")), None)).unwrap();
    settle(&mut engine, &mut events).await;

    mock.push.send(order_event(MASTER, Exec::OrderReplaced, limit_order(7, 100, 1.094, St::OrderStatusAccepted, None), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let amend: proto::ProtoOaAmendOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((amend.order_id, amend.limit_price, amend.stop_loss), (555, Some(1.094), Some(1.092)));

    mock.push.send(order_event(MASTER, Exec::OrderCancelled, limit_order(7, 100, 1.094, St::OrderStatusCancelled, None), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let cancel: proto::ProtoOaCancelOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!(cancel.order_id, 555);
    assert!(mock.trading.try_recv().is_err());
}

#[tokio::test]
async fn live_master_fill_with_a_pending_copy_sends_no_market_order() {
    let reconcile = HashMap::from([
        (MASTER, vec![]),
        (FOLLOWER, vec![]),
    ]);
    let (client, mut events, mut mock) = spawn_mock(reconcile, false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();

    mock.push.send(order_event(MASTER, Exec::OrderAccepted, limit_order(7, 100, 1.095, St::OrderStatusAccepted, None), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let _place = next_trading(&mut mock).await;
    mock.push.send(order_event(FOLLOWER, Exec::OrderAccepted, limit_order(555, 9000, 1.095, St::OrderStatusAccepted, Some("cpy:100")), None)).unwrap();
    settle(&mut engine, &mut events).await;

    mock.push
        .send(order_event(MASTER, Exec::OrderFilled, limit_order(7, 100, 1.095, St::OrderStatusFilled, None), Some(position(100, LOT, 1.095, Some(1.093), Some(1.1), None))))
        .unwrap();
    settle(&mut engine, &mut events).await;
    assert!(mock.trading.try_recv().is_err(), "the follower's own pending copy fills; no market order");
}


#[tokio::test]
async fn resync_after_reconnect_handles_offline_activity_in_dry_run() {
    // Before going offline: master holds #100 and #200, the follower copies #100 (real copy #900).
    let reconcile = HashMap::from([
        (MASTER, vec![position(100, LOT, 1.1, Some(1.098), None, None), position(200, LOT, 1.2, None, None, None)]),
        (FOLLOWER, vec![position(900, LOT, 1.1, Some(1.098), None, Some("cpy:100"))]),
    ]);
    let (client, _events, mut mock) = spawn_mock(reconcile, false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    drain(&mut out);

    // While offline: #100 closed, #200 halved, #300 opened 2 pips from the current price, #400 opened 8 pips away.
    {
        let mut st = mock.state.lock().unwrap();
        st.positions.insert(MASTER, vec![
            position(200, LOT / 2, 1.2, None, None, None),
            position(300, LOT, 1.30000, Some(1.298), None, None),
            position(400, LOT, 1.30060, None, None, None),
        ]);
        st.price = Some(1.30020);
    }
    engine.resync().await.unwrap();
    let evs = drain(&mut out);
    let acts = actions(&evs);
    assert!(acts.iter().all(|(m, _)| *m == Mode::DryRun));
    assert!(acts.iter().any(|(_, d)| d.starts_with("CLOSE 1.00 lots of position #900")), "copy of the closed #100 is closed: {acts:?}");
    assert!(acts.iter().any(|(_, d)| d.starts_with("OPEN BUY 1.00 lots EURUSD (copy of master #300)")), "missed #300 is within 3 pips: {acts:?}");
    assert!(!acts.iter().any(|(_, d)| d.contains("master #400")), "missed #400 moved too far: {acts:?}");
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Notice { message, .. } if message.contains("master #400") && message.contains("4.0 pips"))), "{evs:?}");
    assert!(mock.trading.try_recv().is_err(), "dry-run sends nothing");
}

#[tokio::test]
async fn startup_handles_trades_placed_while_the_copier_was_off() {
    // Master: #100 already copied (#900); #300 opened 2 pips from the current price; #400 4 pips away.
    // Pending: #7 (position 500) not copied; #8 (position 600) already copied as #556.
    let reconcile = HashMap::from([
        (MASTER, vec![position(100, LOT, 1.1, None, None, None), position(300, LOT, 1.30000, Some(1.298), None, None), position(400, LOT, 1.30060, None, None, None)]),
        (FOLLOWER, vec![position(900, LOT, 1.1, None, None, Some("cpy:100"))]),
    ]);
    let (client, _events, mut mock) = spawn_mock(reconcile, false);
    {
        let mut st = mock.state.lock().unwrap();
        st.price = Some(1.30020);
        st.orders.insert(MASTER, vec![limit_order(7, 500, 1.29, St::OrderStatusAccepted, None), limit_order(8, 600, 1.28, St::OrderStatusAccepted, None)]);
        st.orders.insert(FOLLOWER, vec![limit_order(556, 9001, 1.28, St::OrderStatusAccepted, Some("cpy:600"))]);
    }
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let _engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let evs = drain(&mut out);
    let acts = actions(&evs);
    assert!(acts.iter().any(|(_, d)| d.starts_with("OPEN BUY 1.00 lots EURUSD (copy of master #300)")), "near the entry: copied {acts:?}");
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Notice { message, .. } if message.contains("master #400") && message.contains("4.0 pips"))), "{evs:?}");
    assert!(acts.iter().any(|(_, d)| d.contains("(copy of master #500)")), "uncopied pending order is placed: {acts:?}");
    for done in ["master #100", "master #400", "master #600"] {
        assert!(!acts.iter().any(|(_, d)| d.contains(done)), "no action for {done}: {acts:?}");
    }
    assert!(!evs.iter().any(|e| matches!(e, EngineEvent::Notice { message, .. } if message.contains("master #100") || message.contains("master #600"))), "already copied: no notice {evs:?}");
    assert!(mock.trading.try_recv().is_err(), "dry-run sends nothing");
}

#[tokio::test]
async fn live_startup_copies_a_trade_opened_while_off_near_its_entry() {
    let reconcile = HashMap::from([(MASTER, vec![position(300, LOT, 1.30000, None, None, None)]), (FOLLOWER, vec![])]);
    let (client, _events, mut mock) = spawn_mock(reconcile, false);
    mock.state.lock().unwrap().price = Some(1.30010);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let _engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let order: proto::ProtoOaNewOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((order.volume, order.label.as_deref()), (LOT, Some("cpy:300")));
    assert!(mock.trading.try_recv().is_err(), "one copy only");
}

#[tokio::test]
async fn live_resync_closes_orphans_and_trims_offline_reductions() {
    let reconcile = HashMap::from([
        (MASTER, vec![position(100, LOT, 1.1, None, None, None)]),
        (FOLLOWER, vec![position(900, LOT, 1.1, None, None, Some("cpy:100")), position(901, LOT, 1.2, None, None, Some("cpy:777"))]),
    ]);
    let (client, _events, mut mock) = spawn_mock(reconcile, false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    // At startup the orphan copy #901 (its master #777 is gone) is closed.
    let close: proto::ProtoOaClosePositionReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((close.position_id, close.volume), (901, LOT));
    mock.state.lock().unwrap().positions.insert(FOLLOWER, vec![position(900, LOT, 1.1, None, None, Some("cpy:100"))]);

    // Offline: master #100 went 1.00 → 0.30 lots.
    mock.state.lock().unwrap().positions.insert(MASTER, vec![position(100, 3_000_000, 1.1, None, None, None)]);
    engine.resync().await.unwrap();
    let close: proto::ProtoOaClosePositionReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!((close.position_id, close.volume), (900, 7_000_000), "trimmed to the master's size");
    assert!(mock.trading.try_recv().is_err());
}

#[tokio::test]
async fn resync_cancels_copies_of_master_orders_that_vanished_offline() {
    let reconcile = HashMap::new();
    let (client, mut events, mut mock) = spawn_mock(reconcile, false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    mock.push.send(order_event(MASTER, Exec::OrderAccepted, limit_order(7, 100, 1.095, St::OrderStatusAccepted, None), None)).unwrap();
    settle(&mut engine, &mut events).await;
    let _place = next_trading(&mut mock).await;
    // The follower copy exists on the server as #555.
    mock.state.lock().unwrap().orders.insert(FOLLOWER, vec![limit_order(555, 9000, 1.095, St::OrderStatusAccepted, Some("cpy:100"))]);
    // Offline the master cancelled order #7 (reconcile no longer has it).
    engine.resync().await.unwrap();
    let cancel: proto::ProtoOaCancelOrderReq = decode(&next_trading(&mut mock).await).unwrap();
    assert_eq!(cancel.order_id, 555);
    assert!(mock.trading.try_recv().is_err());
}

type Shared<T> = std::sync::Arc<std::sync::Mutex<T>>;

/// Hands out a fresh mock connection (same account state) on every connect.
struct TestConnector {
    state: Shared<MockState>,
    mocks: Shared<Vec<Mock>>,
    refresh_calls: Shared<Vec<bool>>,
    refuse_refresh: bool,
}

impl runner::Connector for TestConnector {
    fn connect(&mut self, refresh_token: bool) -> runner::ConnectFuture<'_> {
        Box::pin(async move {
            self.refresh_calls.lock().unwrap().push(refresh_token);
            if refresh_token && self.refuse_refresh {
                return Err(copier_core::Error::Auth("refresh refused; sign in again".into()));
            }
            let (client, events, mock) = spawn_mock_with_state(self.state.clone(), false);
            self.mocks.lock().unwrap().push(mock);
            Ok((HashMap::from([(MASTER, client.clone()), (FOLLOWER, client)]), events))
        })
    }
}

async fn next_engine_event(out: &mut mpsc::UnboundedReceiver<EngineEvent>, pred: impl Fn(&EngineEvent) -> bool) -> EngineEvent {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            let ev = out.recv().await.expect("engine output closed");
            if pred(&ev) {
                return ev;
            }
        }
    })
    .await
    .expect("expected engine event")
}

#[tokio::test]
async fn supervisor_reconnects_resyncs_and_keeps_copying() {
    let state: Shared<MockState> = Default::default();
    let (client, events, first) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let mocks: Shared<Vec<Mock>> = Default::default();
    let refresh_calls: Shared<Vec<bool>> = Default::default();
    let connector = TestConnector { state: state.clone(), mocks: mocks.clone(), refresh_calls: refresh_calls.clone(), refuse_refresh: false };
    let handle = runner::spawn_supervised(engine, events, connector, None);

    // While the connection is down the master opens #300 near the current price.
    state.lock().unwrap().positions.insert(MASTER, vec![position(300, LOT, 1.1, None, None, None)]);
    state.lock().unwrap().price = Some(1.10010);
    drop(first); // connection lost

    assert!(matches!(next_engine_event(&mut out, |e| matches!(e, EngineEvent::Reconnecting { .. })).await, EngineEvent::Reconnecting { attempt: 1, delay_secs: 1, .. }));
    // Re-sync copies the missed trade (dry run) before reporting success.
    let open = next_engine_event(&mut out, |e| matches!(e, EngineEvent::Action { .. })).await;
    assert!(matches!(&open, EngineEvent::Action { description, .. } if description.contains("copy of master #300")), "{open:?}");
    next_engine_event(&mut out, |e| matches!(e, EngineEvent::Reconnected { attempts: 1 })).await;
    assert_eq!(*refresh_calls.lock().unwrap(), vec![false]);

    // Events on the new connection are processed.
    let push = mocks.lock().unwrap()[0].push.clone();
    push.send(exec_event(MASTER, Exec::OrderFilled, position(400, LOT, 1.2, None, None, None), None, Some((1.2, 1)))).unwrap();
    let act = next_engine_event(&mut out, |e| matches!(e, EngineEvent::Action { description, .. } if description.contains("#400"))).await;
    assert!(matches!(act, EngineEvent::Action { mode: Mode::DryRun, .. }));

    handle.stop();
    tokio::time::timeout(Duration::from_secs(2), handle.join()).await.unwrap().unwrap();
    assert!(mocks.lock().unwrap().iter_mut().all(|m| m.trading.try_recv().is_err()), "dry-run sends nothing");
}

/// A connector whose connection attempt never finishes.
struct HangingConnector;

impl runner::Connector for HangingConnector {
    fn connect(&mut self, _refresh_token: bool) -> runner::ConnectFuture<'_> {
        Box::pin(std::future::pending())
    }
}

#[tokio::test]
async fn stop_does_not_wait_for_a_reconnect_attempt() {
    let state: Shared<MockState> = Default::default();
    let (client, events, first) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let handle = runner::spawn_supervised(engine, events, HangingConnector, None);
    drop(first); // connection lost → reconnect after 1 s, which never completes
    next_engine_event(&mut out, |e| matches!(e, EngineEvent::Reconnecting { .. })).await;
    tokio::time::sleep(Duration::from_millis(1_200)).await;
    handle.stop();
    tokio::time::timeout(Duration::from_millis(500), handle.join()).await.expect("stopped at once").unwrap();
}

#[tokio::test(start_paused = true)]
async fn stop_does_not_wait_for_a_stalled_balance_refresh() {
    let state: Shared<MockState> = Default::default();
    let (client, events, _mock) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    state.lock().unwrap().stall_trader = true;
    let handle = runner::spawn_supervised(engine, events, HangingConnector, None);
    // The 15 s balance refresh starts and waits for an answer that doesn't come
    // (each request would only time out after 15 s).
    tokio::time::sleep(runner::RISK_REFRESH + Duration::from_secs(1)).await;
    assert!(!handle.is_finished());
    handle.stop();
    tokio::time::timeout(Duration::from_secs(1), handle.join()).await.expect("stopped without waiting for the refresh").unwrap();
}

#[tokio::test]
async fn supervisor_refreshes_the_token_and_stops_if_that_is_refused() {
    let state: Shared<MockState> = Default::default();
    let (client, events, first) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let refresh_calls: Shared<Vec<bool>> = Default::default();
    let connector = TestConnector { state, mocks: Default::default(), refresh_calls: refresh_calls.clone(), refuse_refresh: true };
    let handle = runner::spawn_supervised(engine, events, connector, None);

    // cTrader invalidates the token for the master account.
    first
        .push
        .send(envelope(&proto::ProtoOaAccountsTokenInvalidatedEvent { ctid_trader_account_ids: vec![MASTER], reason: Some("token refreshed elsewhere".into()), ..Default::default() }, None))
        .unwrap();
    next_engine_event(&mut out, |e| matches!(e, EngineEvent::Reconnecting { .. })).await;
    let result = tokio::time::timeout(Duration::from_secs(10), handle.join()).await.unwrap();
    assert!(matches!(result, Err(copier_core::Error::Auth(_))), "{result:?}");
    assert_eq!(*refresh_calls.lock().unwrap(), vec![true], "tried exactly one token refresh");
}


#[tokio::test]
async fn daily_loss_guard_stops_new_copies() {
    let state: Shared<MockState> = Default::default();
    // Follower: 100k balance, -4,200 floating → equity 95,800, below the 95k floor + 1k buffer.
    state.lock().unwrap().pnl.insert(FOLLOWER, -420_000);
    let (client, mut events, mut mock) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let mut engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let evs = drain(&mut out);
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Warning { message } if message.contains("daily loss guard"))), "{evs:?}");
    let snap = engine.snapshot();
    assert_eq!(snap.risk.len(), 1);
    assert_eq!((snap.risk[0].login, snap.risk[0].status.equity), (5_100_002, 95_800.0));
    assert!((snap.risk[0].status.daily_used_pct.unwrap() - 84.0).abs() < 1e-9);

    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(100, LOT, 1.1, None, None, None), None, Some((1.1, 1)))).unwrap();
    settle(&mut engine, &mut events).await;
    let evs = drain(&mut out);
    assert!(evs.iter().any(|e| matches!(e, EngineEvent::Notice { message, .. } if message.contains("daily loss guard"))), "{evs:?}");
    assert!(mock.trading.try_recv().is_err(), "no copy while the guard is active");

    // Equity recovers: the guard clears on the next refresh and copying resumes.
    state.lock().unwrap().pnl.insert(FOLLOWER, 0);
    engine.refresh_risk().await;
    assert!(drain(&mut out).iter().any(|e| matches!(e, EngineEvent::Warning { message } if message.contains("back within"))));
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(101, LOT, 1.1, None, None, None), None, Some((1.1, 1)))).unwrap();
    settle(&mut engine, &mut events).await;
    let _open: proto::ProtoOaNewOrderReq = decode(&next_trading(&mut mock).await).unwrap();
}

#[tokio::test]
async fn max_loss_is_static_from_the_initial_deposit() {
    // The follower started as a 100,000.00 account and is down to 92,000.00 when the
    // copier starts. FTMO's max loss stays at 90,000.00 (10% of the initial balance),
    // not 10% below the balance at start.
    let state = std::sync::Arc::new(std::sync::Mutex::new(MockState::default()));
    state.lock().unwrap().balances.insert(FOLLOWER, 9_200_000);
    let (client, _events, _mock) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, _out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::DryRun, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let risk = &engine.snapshot().risk[0];
    assert_eq!((risk.status.account_size, risk.status.max_floor), (100_000.0, Some(90_000.0)));
    assert_eq!(risk.status.account_size_source, copier_core::engine::risk::AccountSizeSource::InitialDeposit);
    assert_eq!(risk.status.daily_floor, Some(92_000.0 - 5_000.0), "5% of the initial balance below the start-of-day balance");
    assert!((risk.status.max_used_pct.unwrap() - 80.0).abs() < 1e-9, "8,000 of the 10,000 allowance lost");
    assert!(risk.status.blocked.is_none(), "92,000 is still above the guard line (90,000 floor + 1% buffer = 91,000)");

    // Down to 90,900: inside the buffer, new copies stop.
    state.lock().unwrap().balances.insert(FOLLOWER, 9_090_000);
    let mut engine = engine;
    engine.refresh_risk().await;
    assert!(engine.snapshot().risk[0].status.blocked.as_deref().is_some_and(|r| r.contains("max loss")));
}

#[tokio::test]
async fn panic_closes_all_copies_cancels_orders_and_pauses() {
    let state: Shared<MockState> = Default::default();
    {
        let mut st = state.lock().unwrap();
        st.positions.insert(MASTER, vec![position(50, LOT, 1.1, None, None, None)]);
        st.positions.insert(FOLLOWER, vec![position(900, LOT, 1.1, None, None, Some("cpy:50")), position(901, LOT, 1.1, None, None, None)]);
        st.orders.insert(MASTER, vec![limit_order(7, 100, 1.095, St::OrderStatusAccepted, None)]);
        st.orders.insert(FOLLOWER, vec![limit_order(555, 9000, 1.095, St::OrderStatusAccepted, Some("cpy:100"))]);
    }
    let (client, events, mut mock) = spawn_mock_with_state(state.clone(), false);
    let (out_tx, mut out) = mpsc::unbounded_channel();
    let engine = Engine::start(setup(Mode::Live, &client, FollowerSettings::new(5_100_002)), out_tx).await.unwrap();
    let (snap_tx, mut snaps) = tokio::sync::watch::channel(EngineSnapshot::default());
    let handle = runner::spawn(engine, events, Some(snap_tx));

    handle.commands().send(runner::Command::Panic).unwrap();
    let mut requests = [next_trading(&mut mock).await, next_trading(&mut mock).await];
    requests.sort_by_key(|r| r.payload_type);
    let cancel: proto::ProtoOaCancelOrderReq = decode(requests.iter().find(|r| r.payload_type == proto::ProtoOaCancelOrderReq::PAYLOAD_TYPE).unwrap()).unwrap();
    let close: proto::ProtoOaClosePositionReq = decode(requests.iter().find(|r| r.payload_type == proto::ProtoOaClosePositionReq::PAYLOAD_TYPE).unwrap()).unwrap();
    assert_eq!((close.position_id, cancel.order_id), (900, 555), "only copier-managed copies; manual #901 untouched");
    assert!(mock.trading.try_recv().is_err());
    tokio::time::timeout(Duration::from_secs(2), snaps.wait_for(|s| s.paused)).await.unwrap().unwrap();
    assert!(next_engine_event(&mut out, |e| matches!(e, EngineEvent::Warning { message } if message.starts_with("PANIC"))).await != EngineEvent::Reconnected { attempts: 0 });

    // New master trades are no longer copied.
    mock.push.send(exec_event(MASTER, Exec::OrderFilled, position(102, LOT, 1.1, None, None, None), None, Some((1.1, 1)))).unwrap();
    next_engine_event(&mut out, |e| matches!(e, EngineEvent::Notice { message, .. } if message.contains("paused"))).await;
    assert!(mock.trading.try_recv().is_err());
    handle.stop();
}
