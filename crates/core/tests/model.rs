use core::{
    configured_panel_snapshots, sort_snapshots, MemorySecretStore, ProviderId, ProviderKind,
    ProviderSnapshot, QuotaWindow, SecretStore, SnapshotStatus,
};

#[test]
fn all_ordered_is_alphabetical_with_opencode_last() {
    assert_eq!(
        ProviderId::all_ordered(),
        [
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi,
            ProviderId::OpenCode,
        ]
    );
}

#[test]
fn provider_kind_splits_remote_and_local() {
    for p in [
        ProviderId::Antigravity,
        ProviderId::Claude,
        ProviderId::Codex,
        ProviderId::Kimi,
    ] {
        assert_eq!(p.kind(), ProviderKind::Remote);
    }
    assert_eq!(ProviderId::OpenCode.kind(), ProviderKind::Local);
    assert_eq!(ProviderId::OpenCode.display_name(), "OpenCode");
    assert_eq!(ProviderId::OpenCode.vault_id(), "opencode");
}

#[test]
fn sort_snapshots_orders_by_display_name() {
    let mk = |p: ProviderId| ProviderSnapshot {
        provider: p,
        account_id: "default".to_string(),
        account_label: None,
        auth_method: None,
        plan: None,
        windows: vec![],
        balances: vec![],
        status: SnapshotStatus::Ok,
        fetched_at_unix: 0,
        stale: false,
        detail: None,
        detail_value: None,
    };
    let mut snaps = vec![
        mk(ProviderId::OpenCode),
        mk(ProviderId::Kimi),
        mk(ProviderId::Claude),
        mk(ProviderId::Antigravity),
        mk(ProviderId::Codex),
    ];
    sort_snapshots(&mut snaps);
    let ids: Vec<ProviderId> = snaps.iter().map(|s| s.provider).collect();
    assert_eq!(
        ids,
        vec![
            ProviderId::Antigravity,
            ProviderId::Claude,
            ProviderId::Codex,
            ProviderId::Kimi,
            ProviderId::OpenCode,
        ]
    );
}

#[test]
fn remaining_percent_clamps_used_percent() {
    let mk = |used: f64| QuotaWindow {
        id: "w".into(),
        label: "w".into(),
        used_percent: used,
        resets_at_unix: None,
        window_seconds: None,
    };
    assert_eq!(mk(30.0).remaining_percent(), 70.0);
    assert_eq!(mk(120.0).remaining_percent(), 0.0);
    assert_eq!(mk(0.0).remaining_percent(), 100.0);
}

#[test]
fn memory_secret_store_round_trips_and_deletes() {
    let store = MemorySecretStore::default();
    assert!(store.get(ProviderId::Claude, "default").unwrap().is_none());
    store.set(ProviderId::Claude, "default", "sk-test").unwrap();
    assert_eq!(
        store.get(ProviderId::Claude, "default").unwrap().as_deref(),
        Some("sk-test")
    );
    store.delete(ProviderId::Claude, "default").unwrap();
    assert!(store.get(ProviderId::Claude, "default").unwrap().is_none());
}

fn snap(provider: ProviderId, status: SnapshotStatus) -> ProviderSnapshot {
    ProviderSnapshot {
        provider,
        account_id: "default".to_string(),
        account_label: None,
        auth_method: None,
        plan: None,
        windows: vec![],
        balances: vec![],
        status,
        fetched_at_unix: 0,
        stale: false,
        detail: None,
        detail_value: None,
    }
}

#[test]
fn configured_panel_snapshots_drops_auth_required_and_preserves_order() {
    // Display order is caller-defined (service registry order): the
    // filter only drops AuthRequired, it must not re-sort.
    let snaps = vec![
        snap(ProviderId::Kimi, SnapshotStatus::Ok),
        snap(ProviderId::Claude, SnapshotStatus::AuthRequired),
        snap(ProviderId::Antigravity, SnapshotStatus::Ok),
        snap(ProviderId::Codex, SnapshotStatus::AuthExpired),
    ];
    let panel = configured_panel_snapshots(&snaps);
    let ids: Vec<ProviderId> = panel.iter().map(|s| s.provider).collect();
    assert_eq!(
        ids,
        vec![ProviderId::Kimi, ProviderId::Antigravity, ProviderId::Codex]
    );
}

#[test]
fn configured_panel_snapshots_empty_when_none_configured() {
    let snaps = vec![
        snap(ProviderId::Claude, SnapshotStatus::AuthRequired),
        snap(ProviderId::Kimi, SnapshotStatus::AuthRequired),
    ];
    assert!(configured_panel_snapshots(&snaps).is_empty());
    assert!(configured_panel_snapshots(&[]).is_empty());
}
