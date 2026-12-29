//! pins 只读语义回归测试：GET/HEAD 不得改写 `fake_pins.json`，仅 POST/DELETE 落盘。

use serde_json::{Value, json};

use super::{get, get_q, send, setup};

const PINS: &str = "/backend-api/pins";

#[tokio::test]
async fn pins_get_and_head_are_read_only() {
    let (_dir, cfg, runtime) = setup("extra5-pins-readonly");
    let file = cfg.data.dir.join("fake_pins.json");
    let item = "/backend-api/pins/feature/alpha";

    // 空状态：GET（集合/条目）与 HEAD 只读返回列表，不得创建状态文件。
    assert_eq!(get("pins", &runtime, &cfg, PINS).await, json!([]));
    assert_eq!(get("pins", &runtime, &cfg, item).await, json!([]));
    assert_eq!(
        send("pins", &runtime, &cfg, "HEAD", item, "").await,
        json!([])
    );
    assert!(!file.exists(), "GET/HEAD 不得创建 fake_pins.json");

    // POST 持久化到 fake_pins.json。
    let created = send("pins", &runtime, &cfg, "POST", item, "").await;
    assert_eq!(created, json!({"success": true}));
    let before = std::fs::read(&file).expect("POST 后应落盘");
    let doc: Value = serde_json::from_slice(&before).expect("落盘应为合法 JSON");
    assert_eq!(doc["pins"].as_array().map(Vec::len), Some(1));
    assert_eq!(doc["pins"][0]["item_type"], "feature");
    assert_eq!(doc["pins"][0]["item"]["id"], "alpha");

    // 有状态后 GET（集合/带 query/条目）与 HEAD 均只读：返回列表且文件字节不变。
    assert_eq!(
        get("pins", &runtime, &cfg, PINS)
            .await
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        get_q("pins", &runtime, &cfg, PINS, "item_type=other").await,
        json!([])
    );
    assert_eq!(
        get("pins", &runtime, &cfg, item)
            .await
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        send("pins", &runtime, &cfg, "HEAD", item, "")
            .await
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(
        std::fs::read(&file).expect("状态文件仍在"),
        before,
        "GET/HEAD 不得改写 fake_pins.json"
    );

    // DELETE 移除并落盘。
    let deleted = send("pins", &runtime, &cfg, "DELETE", item, "").await;
    assert_eq!(deleted, json!({"success": true}));
    let after: Value =
        serde_json::from_slice(&std::fs::read(&file).expect("DELETE 后应落盘")).unwrap();
    assert_eq!(after["pins"], json!([]));
    assert_eq!(get("pins", &runtime, &cfg, PINS).await, json!([]));
}
