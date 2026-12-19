//! Pure decision logic: master change + follower state → follower actions.

use super::classify::{CloseCause, MasterChange, ProtectionCause};
use super::model::{BreakEven, PositionSnapshot, Protection, copy_label};
use super::settings::FollowerSettings;
use crate::copy::protection::{self, Levels, RelativeLevels, TpLevel};
use crate::copy::volume::{self, PartialClose, VolumeCap, VolumeDecision, VolumeSkip};
use crate::copy::{Side, SlTpMode, SymbolSpec};

/// What the planner knows about one follower for one master change.
#[derive(Debug, Clone)]
pub struct FollowerView<'a> {
    pub account_id: i64,
    pub settings: &'a FollowerSettings,
    /// Master's spec for the traded symbol.
    pub master_spec: Option<&'a SymbolSpec>,
    /// Symbol name, for the follower's allow-list.
    pub symbol_name: Option<&'a str>,
    /// Follower's spec for the same symbol (matched by name), if it has it.
    pub spec: Option<&'a SymbolSpec>,
    /// Follower positions copying the master position.
    pub linked: Vec<&'a PositionSnapshot>,
}

/// Open a follower position (market-range order).
#[derive(Debug, Clone, PartialEq)]
pub struct OpenOrder {
    pub account_id: i64,
    pub master_position_id: i64,
    /// Follower's symbol id.
    pub symbol_id: i64,
    pub side: Side,
    pub volume: i64,
    /// Master fill price: centre of the slippage range and anchor of relative SL/TP.
    pub base_price: f64,
    /// `None` sends a plain market order (no slippage limit).
    pub slippage_points: Option<i32>,
    /// SL/TP as distances from the fill (market orders reject absolute prices).
    pub relative: RelativeLevels,
    /// Advanced TP levels with prices relative to `base_price`; sent as distances.
    pub tp_levels: Vec<TpLevel>,
    pub break_even: Option<BreakEven>,
    pub trailing: bool,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CloseOrder {
    pub account_id: i64,
    pub position_id: i64,
    pub master_position_id: i64,
    pub volume: i64,
    pub full: bool,
}

/// Replace a follower position's protection (SL, TP, levels, BE, trailing).
#[derive(Debug, Clone, PartialEq)]
pub struct AmendOrder {
    pub account_id: i64,
    pub position_id: i64,
    pub master_position_id: i64,
    pub protection: Protection,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Open(OpenOrder),
    Close(CloseOrder),
    Amend(AmendOrder),
}

impl Action {
    pub fn account_id(&self) -> i64 {
        match self {
            Action::Open(o) => o.account_id,
            Action::Close(c) => c.account_id,
            Action::Amend(a) => a.account_id,
        }
    }

    pub fn master_position_id(&self) -> i64 {
        match self {
            Action::Open(o) => o.master_position_id,
            Action::Close(c) => c.master_position_id,
            Action::Amend(a) => a.master_position_id,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum NoticeKind {
    /// The follower will not get this copy/change.
    Skipped,
    /// Copied, but changed (capped volume, dropped TP levels, …).
    Adjusted,
    /// Intentionally nothing to do.
    Info,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notice {
    pub account_id: i64,
    pub master_position_id: i64,
    pub kind: NoticeKind,
    pub message: String,
}

#[derive(Debug, Default, Clone, PartialEq)]
pub struct Plan {
    pub actions: Vec<Action>,
    pub notices: Vec<Notice>,
}

impl Plan {
    fn notice(&mut self, f: &FollowerView<'_>, master_position_id: i64, kind: NoticeKind, message: impl Into<String>) {
        self.notices.push(Notice { account_id: f.account_id, master_position_id, kind, message: message.into() });
    }
}

/// Decides what every enabled follower should do about `change`.
pub fn plan(change: &MasterChange, followers: &[FollowerView<'_>]) -> Plan {
    let mut plan = Plan::default();
    for f in followers.iter().filter(|f| f.settings.enabled) {
        match change {
            MasterChange::Opened { position, fill_price, .. } => {
                plan_open(&mut plan, f, position, position.volume, *fill_price);
            }
            // Added volume is copied as a separate follower position linked to
            // the same master position; closes and amendments cover all of them.
            MasterChange::Increased { position, added, fill_price } => {
                plan_open(&mut plan, f, position, *added, *fill_price);
            }
            MasterChange::Reduced { position, closed, before, cause } => {
                plan_reduce(&mut plan, f, position.position_id, *closed, *before, *cause);
            }
            MasterChange::Closed { position, .. } => {
                for l in &f.linked {
                    plan.actions.push(Action::Close(CloseOrder {
                        account_id: f.account_id,
                        position_id: l.position_id,
                        master_position_id: position.position_id,
                        volume: l.volume,
                        full: true,
                    }));
                }
            }
            MasterChange::ProtectionChanged { position, cause, .. } => {
                plan_protection(&mut plan, f, position, *cause);
            }
        }
    }
    plan
}

fn lots(v: i64, spec: &SymbolSpec) -> String {
    format!("{:.2}", spec.volume_to_lots(v))
}

fn plan_open(plan: &mut Plan, f: &FollowerView<'_>, master: &PositionSnapshot, master_volume: i64, fill_price: Option<f64>) {
    let mid = master.position_id;
    if !f.settings.copies_symbol(f.symbol_name) {
        return plan.notice(f, mid, NoticeKind::Skipped, format!("{} is not in this follower's symbol list", f.symbol_name.unwrap_or("symbol")));
    }
    let (Some(mspec), Some(spec)) = (f.master_spec, f.spec) else {
        return plan.notice(f, mid, NoticeKind::Skipped, format!("{} is not available on this follower", f.symbol_name.unwrap_or("symbol")));
    };
    let Some(base_price) = fill_price.or(master.entry) else {
        return plan.notice(f, mid, NoticeKind::Skipped, "master fill price unknown");
    };

    let volume = match volume::follower_volume(master_volume, mspec, spec, &f.settings.volume_rules()) {
        VolumeDecision::Copy { volume, capped } => {
            match capped {
                Some(VolumeCap::MaxLots { requested }) => plan.notice(
                    f,
                    mid,
                    NoticeKind::Adjusted,
                    format!("capped at max_lots: {} lots instead of {}", lots(volume, spec), lots(requested, spec)),
                ),
                Some(VolumeCap::SymbolMax { requested }) => plan.notice(
                    f,
                    mid,
                    NoticeKind::Adjusted,
                    format!("capped at symbol maximum: {} lots instead of {}", lots(volume, spec), lots(requested, spec)),
                ),
                None => {}
            }
            volume
        }
        VolumeDecision::Skip(VolumeSkip::BelowMinimum { computed, min }) => {
            return plan.notice(
                f,
                mid,
                NoticeKind::Skipped,
                format!("{} lots after multiplier is below the minimum {} lots", lots(computed, spec), lots(min, spec)),
            );
        }
        VolumeDecision::Skip(VolumeSkip::InvalidMultiplier) => {
            return plan.notice(f, mid, NoticeKind::Skipped, "invalid multiplier");
        }
    };

    let p = &master.protection;
    let relative = protection::relative_levels(master.side, base_price, Levels { stop_loss: p.stop_loss, take_profit: p.take_profit });
    if (p.stop_loss.is_some() && relative.stop_loss.is_none()) || (p.take_profit.is_some() && relative.take_profit.is_none()) {
        plan.notice(f, mid, NoticeKind::Info, "SL/TP beyond entry; it will be set right after the fill");
    }
    let scaled = protection::scale_tp_levels(&p.tp_levels, master.volume, volume, spec, SlTpMode::Absolute, base_price, base_price);
    if scaled.dropped > 0 {
        plan.notice(f, mid, NoticeKind::Adjusted, format!("{} TP level(s) too small for this follower's size were dropped", scaled.dropped));
    }

    plan.actions.push(Action::Open(OpenOrder {
        account_id: f.account_id,
        master_position_id: mid,
        symbol_id: spec.symbol_id,
        side: master.side,
        volume,
        base_price,
        slippage_points: f.settings.max_slippage_pips.map(|pips| protection::pips_to_points(pips, spec)),
        relative,
        tp_levels: scaled.levels,
        break_even: p.break_even,
        trailing: p.trailing && relative.stop_loss.is_some(),
        label: copy_label(mid),
    }));
}

fn plan_reduce(plan: &mut Plan, f: &FollowerView<'_>, mid: i64, closed: i64, before: i64, cause: CloseCause) {
    let Some(spec) = f.spec else {
        if !f.linked.is_empty() {
            plan.notice(f, mid, NoticeKind::Skipped, "symbol spec unavailable; partial close not mirrored");
        }
        return;
    };
    for l in &f.linked {
        if cause == CloseCause::Protection && !l.protection.tp_levels.is_empty() {
            plan.notice(f, mid, NoticeKind::Info, "master TP level hit; the follower's own TP level handles it");
            continue;
        }
        match volume::partial_close_volume(closed, before, l.volume, spec) {
            PartialClose::Full => plan.actions.push(Action::Close(CloseOrder {
                account_id: f.account_id,
                position_id: l.position_id,
                master_position_id: mid,
                volume: l.volume,
                full: true,
            })),
            PartialClose::Partial(volume) => plan.actions.push(Action::Close(CloseOrder {
                account_id: f.account_id,
                position_id: l.position_id,
                master_position_id: mid,
                volume,
                full: false,
            })),
            PartialClose::Skip { .. } => plan.notice(
                f,
                mid,
                NoticeKind::Skipped,
                format!("proportional partial close of a {} lot position is below the volume step", lots(l.volume, spec)),
            ),
        }
    }
}

fn plan_protection(plan: &mut Plan, f: &FollowerView<'_>, master: &PositionSnapshot, cause: ProtectionCause) {
    let mid = master.position_id;
    for l in &f.linked {
        let Some(spec) = f.spec else {
            plan.notice(f, mid, NoticeKind::Skipped, "symbol spec unavailable; SL/TP change not mirrored");
            continue;
        };
        if cause == ProtectionCause::BreakEven && l.protection.break_even.is_some() {
            plan.notice(f, mid, NoticeKind::Info, "master hit break-even; the follower's own break-even handles it");
            continue;
        }
        if let Some(action) = amend_if_needed(master, l, f.settings, spec) {
            plan.actions.push(action);
        }
    }
}

/// The protection a follower position should have, given the master's.
pub fn target_protection(master: &PositionSnapshot, follower: &PositionSnapshot, settings: &FollowerSettings, spec: &SymbolSpec) -> Protection {
    let mode = settings.sl_tp_mode;
    let master_entry = master.entry.or(follower.entry).unwrap_or(0.0);
    let follower_entry = follower.entry.unwrap_or(master_entry);
    let p = &master.protection;
    let levels = protection::follower_levels(
        mode,
        master_entry,
        follower_entry,
        Levels { stop_loss: p.stop_loss, take_profit: p.take_profit },
        spec,
    );
    let tp_levels = protection::scale_tp_levels(&p.tp_levels, master.volume, follower.volume, spec, mode, master_entry, follower_entry).levels;
    let mut target = Protection {
        stop_loss: levels.stop_loss,
        take_profit: levels.take_profit,
        tp_levels,
        break_even: p.break_even,
        trailing: p.trailing,
    };
    // A trailing follower stop moves on its own; never drag it back to the master's.
    if target.trailing && follower.protection.trailing {
        target.stop_loss = follower.protection.stop_loss;
    }
    target
}

/// An amendment bringing `follower` in line with `master`, if it differs.
/// Used after master SL/TP changes and right after a follower fill.
pub fn amend_if_needed(master: &PositionSnapshot, follower: &PositionSnapshot, settings: &FollowerSettings, spec: &SymbolSpec) -> Option<Action> {
    let target = target_protection(master, follower, settings, spec);
    (!target.approx_eq(&follower.protection, spec)).then_some(Action::Amend(AmendOrder {
        account_id: follower.account_id,
        position_id: follower.position_id,
        master_position_id: master.position_id,
        protection: target,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::copy::test_support::eurusd;

    const LOT: i64 = 10_000_000;
    const F: i64 = 2;

    fn master() -> PositionSnapshot {
        PositionSnapshot {
            account_id: 1,
            position_id: 100,
            symbol_id: 1,
            side: Side::Buy,
            volume: LOT,
            entry: Some(1.10000),
            protection: Protection { stop_loss: Some(1.09800), take_profit: Some(1.10500), ..Default::default() },
            label: None,
        }
    }

    fn follower_pos(volume: i64, entry: f64, protection: Protection) -> PositionSnapshot {
        PositionSnapshot {
            account_id: F,
            position_id: 555,
            symbol_id: 1,
            side: Side::Buy,
            volume,
            entry: Some(entry),
            protection,
            label: Some(copy_label(100)),
        }
    }

    fn view<'a>(settings: &'a FollowerSettings, spec: &'a SymbolSpec, linked: Vec<&'a PositionSnapshot>) -> FollowerView<'a> {
        FollowerView { account_id: F, settings, master_spec: Some(spec), symbol_name: Some("EURUSD"), spec: Some(spec), linked }
    }

    fn opened(position: PositionSnapshot, fill: f64) -> MasterChange {
        MasterChange::Opened { position, fill_price: Some(fill), fill_time_ms: Some(1) }
    }

    fn only_open(plan: &Plan) -> &OpenOrder {
        match plan.actions.as_slice() {
            [Action::Open(o)] => o,
            other => panic!("expected one open, got {other:?} / {:?}", plan.notices),
        }
    }

    #[test]
    fn open_copies_with_multiplier_relative_levels_and_slippage() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.multiplier = 0.5;
        let p = plan(&opened(master(), 1.10000), &[view(&s, &spec, vec![])]);
        let o = only_open(&p);
        assert_eq!(o.account_id, F);
        assert_eq!(o.volume, LOT / 2);
        assert_eq!(o.side, Side::Buy);
        assert_eq!(o.base_price, 1.10000);
        assert_eq!(o.slippage_points, Some(30), "3 pips on 5-digit FX");
        assert_eq!(o.relative, RelativeLevels { stop_loss: Some(200), take_profit: Some(500) });
        assert_eq!(o.label, "cpy:100");
        assert!(p.notices.is_empty());
    }

    #[test]
    fn open_without_slippage_limit_and_with_tp_levels_and_break_even() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.max_slippage_pips = None;
        s.multiplier = 2.0;
        let mut m = master();
        m.protection.tp_levels = vec![TpLevel { price: 1.102, volume: LOT / 2 }];
        m.protection.break_even = Some(BreakEven { trigger_pips: 10, extra_pips: 1 });
        m.protection.trailing = true;
        let p = plan(&opened(m, 1.1), &[view(&s, &spec, vec![])]);
        let o = only_open(&p);
        assert_eq!(o.slippage_points, None);
        assert_eq!(o.tp_levels, vec![TpLevel { price: 1.102, volume: LOT }]);
        assert_eq!(o.break_even, Some(BreakEven { trigger_pips: 10, extra_pips: 1 }));
        assert!(o.trailing);
    }

    #[test]
    fn open_skips_and_adjusts_with_reasons() {
        let spec = eurusd();

        let mut tiny = FollowerSettings::new(7);
        tiny.multiplier = 0.001;
        let p = plan(&opened(master(), 1.1), &[view(&tiny, &spec, vec![])]);
        assert!(p.actions.is_empty());
        assert_eq!(p.notices[0].kind, NoticeKind::Skipped);
        assert!(p.notices[0].message.contains("below the minimum"), "{:?}", p.notices);

        let mut capped = FollowerSettings::new(7);
        capped.multiplier = 5.0;
        capped.max_lots = Some(2.0);
        let p = plan(&opened(master(), 1.1), &[view(&capped, &spec, vec![])]);
        assert_eq!(only_open(&p).volume, 2 * LOT);
        assert_eq!(p.notices[0].kind, NoticeKind::Adjusted);
        assert!(p.notices[0].message.contains("2.00 lots instead of 5.00"));

        let mut filtered = FollowerSettings::new(7);
        filtered.symbols = Some(vec!["XAUUSD".into()]);
        let p = plan(&opened(master(), 1.1), &[view(&filtered, &spec, vec![])]);
        assert!(p.actions.is_empty());
        assert!(p.notices[0].message.contains("symbol list"));

        let s = FollowerSettings::new(7);
        let mut missing = view(&s, &spec, vec![]);
        missing.spec = None;
        let p = plan(&opened(master(), 1.1), &[missing]);
        assert!(p.notices[0].message.contains("not available"));
    }

    #[test]
    fn disabled_followers_are_ignored_silently() {
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.enabled = false;
        assert_eq!(plan(&opened(master(), 1.1), &[view(&s, &spec, vec![])]), Plan::default());
    }

    #[test]
    fn open_with_sl_beyond_entry_defers_it_to_post_fill_amend() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut m = master();
        m.protection.stop_loss = Some(1.1010); // buy with SL above entry (edge case)
        let p = plan(&opened(m, 1.1), &[view(&s, &spec, vec![])]);
        assert_eq!(only_open(&p).relative.stop_loss, None);
        assert!(!only_open(&p).trailing);
        assert_eq!(p.notices[0].kind, NoticeKind::Info);
    }

    #[test]
    fn increase_opens_an_additional_linked_copy() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let existing = follower_pos(LOT, 1.1, Protection::default());
        let mut m = master();
        m.volume = 2 * LOT;
        let change = MasterChange::Increased { position: m, added: LOT, fill_price: Some(1.1010) };
        let p = plan(&change, &[view(&s, &spec, vec![&existing])]);
        let o = only_open(&p);
        assert_eq!(o.volume, LOT);
        assert_eq!(o.base_price, 1.1010);
    }

    #[test]
    fn full_close_closes_every_linked_position() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let a = follower_pos(LOT, 1.1, Protection::default());
        let mut b = follower_pos(LOT / 2, 1.1, Protection::default());
        b.position_id = 556;
        let change = MasterChange::Closed { position: master(), cause: CloseCause::Manual };
        let p = plan(&change, &[view(&s, &spec, vec![&a, &b])]);
        assert_eq!(
            p.actions,
            vec![
                Action::Close(CloseOrder { account_id: F, position_id: 555, master_position_id: 100, volume: LOT, full: true }),
                Action::Close(CloseOrder { account_id: F, position_id: 556, master_position_id: 100, volume: LOT / 2, full: true }),
            ]
        );
        // Nothing linked → nothing to do.
        assert_eq!(plan(&change, &[view(&s, &spec, vec![])]), Plan::default());
    }

    #[test]
    fn manual_partial_close_is_proportional() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let f = follower_pos(2 * LOT, 1.1, Protection::default());
        let mut m = master();
        m.volume = LOT / 2;
        let change = MasterChange::Reduced { position: m, closed: LOT / 2, before: LOT, cause: CloseCause::Manual };
        let p = plan(&change, &[view(&s, &spec, vec![&f])]);
        assert_eq!(
            p.actions,
            vec![Action::Close(CloseOrder { account_id: F, position_id: 555, master_position_id: 100, volume: LOT, full: false })]
        );
    }

    #[test]
    fn tp_level_hit_is_left_to_follower_unless_it_has_no_levels() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut m = master();
        m.volume = LOT / 2;
        let change = MasterChange::Reduced { position: m, closed: LOT / 2, before: LOT, cause: CloseCause::Protection };

        let with_levels = follower_pos(LOT, 1.1, Protection { tp_levels: vec![TpLevel { price: 1.102, volume: LOT / 2 }], ..Default::default() });
        let p = plan(&change, &[view(&s, &spec, vec![&with_levels])]);
        assert!(p.actions.is_empty());
        assert_eq!(p.notices[0].kind, NoticeKind::Info);

        // Follower's level was dropped (too small) → mirror the close instead.
        let without = follower_pos(LOT, 1.1, Protection::default());
        let p = plan(&change, &[view(&s, &spec, vec![&without])]);
        assert!(matches!(p.actions.as_slice(), [Action::Close(CloseOrder { volume, full: false, .. })] if *volume == LOT / 2));
    }

    #[test]
    fn protection_change_amends_per_mode() {
        let spec = eurusd();
        let mut m = master();
        m.protection.stop_loss = Some(1.09900);
        let change = MasterChange::ProtectionChanged { position: m.clone(), previous: master().protection, cause: ProtectionCause::Manual };
        // Follower filled 1.5 pips worse, currently mirrors the old SL relatively.
        let f = follower_pos(LOT, 1.10015, Protection { stop_loss: Some(1.09815), take_profit: Some(1.10515), ..Default::default() });

        let rel = FollowerSettings::new(7);
        match plan(&change, &[view(&rel, &spec, vec![&f])]).actions.as_slice() {
            [Action::Amend(a)] => {
                assert_eq!(a.protection.stop_loss, Some(1.09915));
                assert_eq!(a.protection.take_profit, Some(1.10515));
            }
            other => panic!("{other:?}"),
        }

        let mut abs = FollowerSettings::new(7);
        abs.sl_tp_mode = SlTpMode::Absolute;
        match plan(&change, &[view(&abs, &spec, vec![&f])]).actions.as_slice() {
            [Action::Amend(a)] => {
                assert_eq!(a.protection.stop_loss, Some(1.09900));
                assert_eq!(a.protection.take_profit, Some(1.10500));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn no_amend_when_already_in_line() {
        let spec = eurusd();
        let s = FollowerSettings::new(7); // relative
        let f = follower_pos(LOT, 1.10015, Protection { stop_loss: Some(1.09815), take_profit: Some(1.10515), ..Default::default() });
        assert_eq!(amend_if_needed(&master(), &f, &s, &spec), None);
    }

    #[test]
    fn post_fill_amend_in_absolute_mode() {
        // Market copy filled with relative SL/TP; absolute mode then snaps to master prices.
        let spec = eurusd();
        let mut s = FollowerSettings::new(7);
        s.sl_tp_mode = SlTpMode::Absolute;
        let f = follower_pos(LOT, 1.10015, Protection { stop_loss: Some(1.09815), take_profit: Some(1.10515), ..Default::default() });
        match amend_if_needed(&master(), &f, &s, &spec) {
            Some(Action::Amend(a)) => {
                assert_eq!(a.protection.stop_loss, Some(1.098));
                assert_eq!(a.protection.take_profit, Some(1.105));
                assert_eq!(a.position_id, 555);
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn break_even_trigger_left_to_follower_and_trailing_stop_not_overridden() {
        let spec = eurusd();
        let s = FollowerSettings::new(7);
        let mut m = master();
        m.protection.break_even = Some(BreakEven { trigger_pips: 10, extra_pips: 0 });
        m.protection.stop_loss = Some(1.1);
        let f = follower_pos(LOT, 1.1, Protection { break_even: Some(BreakEven { trigger_pips: 10, extra_pips: 0 }), ..Default::default() });
        let change = MasterChange::ProtectionChanged { position: m, previous: master().protection, cause: ProtectionCause::BreakEven };
        let p = plan(&change, &[view(&s, &spec, vec![&f])]);
        assert!(p.actions.is_empty());
        assert_eq!(p.notices[0].kind, NoticeKind::Info);

        // Trailing on both: TP change is mirrored, follower's trailed SL kept.
        let mut m = master();
        m.protection.trailing = true;
        m.protection.take_profit = Some(1.1060);
        let f = follower_pos(LOT, 1.1, Protection { stop_loss: Some(1.0995), take_profit: Some(1.105), trailing: true, ..Default::default() });
        match amend_if_needed(&m, &f, &s, &spec) {
            Some(Action::Amend(a)) => {
                assert_eq!(a.protection.stop_loss, Some(1.0995));
                assert_eq!(a.protection.take_profit, Some(1.106));
            }
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn plans_for_each_follower_independently() {
        let spec = eurusd();
        let a = FollowerSettings::new(7);
        let mut b = FollowerSettings::new(8);
        b.multiplier = 3.0;
        let mut vb = view(&b, &spec, vec![]);
        vb.account_id = 3;
        let p = plan(&opened(master(), 1.1), &[view(&a, &spec, vec![]), vb]);
        let vols: Vec<(i64, i64)> = p.actions.iter().map(|a| match a {
            Action::Open(o) => (o.account_id, o.volume),
            _ => unreachable!(),
        }).collect();
        assert_eq!(vols, vec![(F, LOT), (3, 3 * LOT)]);
    }
}
