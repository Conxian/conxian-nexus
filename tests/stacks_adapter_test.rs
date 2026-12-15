use conxian_nexus::config::Config;
use conxian_nexus::executor::stacks::{StacksAdapter, StacksTransaction};
use conxian_nexus::storage::Storage;
use conxian_nexus::verification::trust::{AnchorChain, TrustAnchor, TrustAnchorRegistry};
use std::sync::Arc;

fn tx_id() -> String {
    "0x1234567890abcdef1234567890abcdef1234567890abcdef1234567890abcdef".to_string()
}

fn anchored_adapter(tx: &StacksTransaction) -> StacksAdapter {
    let config = Config::default_test();
    let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
    let leaf: [u8; 32] = hex::decode(&tx.tx_id[2..]).unwrap().try_into().unwrap();
    let anchor = TrustAnchor::new(
        AnchorChain::Stacks,
        tx.block_height,
        &tx.block_id,
        hex::encode(leaf),
    );
    let anchors = Arc::new(TrustAnchorRegistry::new().with_anchor(anchor).unwrap());
    StacksAdapter::new(storage).with_trust_anchors(anchors)
}

#[tokio::test]
async fn test_stacks_adapter_anchored_inclusion() {
    let tx = StacksTransaction {
        tx_id: tx_id(),
        block_height: 100,
        sender: "SP2J6ZY48GV1EZ5V2V5RB9MP66SW86PYKKQ9H6DPR".to_string(),
        amount_sbtc: 1000,
        block_id: "0x00000000000000000000000000000000000000000000000000000000000000aa".to_string(),
        merkle_index: 0,
        merkle_path: vec![],
    };
    let adapter = anchored_adapter(&tx);

    let result = adapter.verify_transaction(&tx).await.unwrap();
    assert!(result.valid);
    assert!(result.status.contains("anchored block"));
}

#[tokio::test]
async fn test_stacks_adapter_structural_validation() {
    let config = Config::default_test();
    let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
    let adapter = StacksAdapter::new(storage);

    let invalid_tx_id = StacksTransaction {
        tx_id: "invalid".to_string(),
        block_height: 100,
        sender: "SP2J6ZY48GV1EZ5V2V5RB9MP66SW86PYKKQ9H6DPR".to_string(),
        amount_sbtc: 1000,
        ..Default::default()
    };
    let result = adapter.verify_transaction(&invalid_tx_id).await.unwrap();
    assert!(!result.valid);
    assert!(result.status.contains("Invalid transaction ID format"));

    let zero_amount_tx = StacksTransaction {
        tx_id: tx_id(),
        block_height: 100,
        sender: "SP2J6ZY48GV1EZ5V2V5RB9MP66SW86PYKKQ9H6DPR".to_string(),
        amount_sbtc: 0,
        ..Default::default()
    };
    let result = adapter.verify_transaction(&zero_amount_tx).await.unwrap();
    assert!(!result.valid);
    assert!(result.status.contains("Zero amount sBTC transaction"));
}

#[tokio::test]
async fn test_stacks_adapter_rejects_unanchored_tx() {
    let config = Config::default_test();
    let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
    let adapter = StacksAdapter::new(storage);

    let tx = StacksTransaction {
        tx_id: tx_id(),
        block_height: 100,
        sender: "SP2J6ZY48GV1EZ5V2V5RB9MP66SW86PYKKQ9H6DPR".to_string(),
        amount_sbtc: 1000,
        block_id: "0x00000000000000000000000000000000000000000000000000000000000000aa".to_string(),
        ..Default::default()
    };
    let result = adapter.verify_transaction(&tx).await.unwrap();
    assert!(!result.valid);
    assert!(result.status.contains("unanchored"));
}

#[tokio::test]
async fn test_stacks_adapter_rejects_wrong_anchor_root() {
    let tx = StacksTransaction {
        tx_id: tx_id(),
        block_height: 100,
        sender: "SP2J6ZY48GV1EZ5V2V5RB9MP66SW86PYKKQ9H6DPR".to_string(),
        amount_sbtc: 1000,
        block_id: "0x00000000000000000000000000000000000000000000000000000000000000aa".to_string(),
        merkle_index: 0,
        merkle_path: vec![],
    };
    let config = Config::default_test();
    let storage = Arc::new(Storage::from_config_lazy(&config).unwrap());
    let anchor = TrustAnchor::new(
        AnchorChain::Stacks,
        tx.block_height,
        &tx.block_id,
        "0x00000000000000000000000000000000000000000000000000000000000000ff",
    );
    let anchors = Arc::new(TrustAnchorRegistry::new().with_anchor(anchor).unwrap());
    let adapter = StacksAdapter::new(storage).with_trust_anchors(anchors);

    let result = adapter.verify_transaction(&tx).await.unwrap();
    assert!(!result.valid);
    assert!(result.status.contains("unanchored"));
}
