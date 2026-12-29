//! Guardian 关闭 + 主控 `reasoning_effort` 的本机回环 E2E（由 `native_e2e_tests.rs` 以 `#[path]` 引入）。

use super::*;

#[tokio::test(flavor = "multi_thread")]
async fn e2e_guardian_off_allows_action_and_sends_reasoning_effort() {
    let script = FakeScript::new(&[r#"{"actions":[{"type":"computer.stop"}]}"#], &[]);
    let fake = spawn_fake_openai(script).await;
    let (_dir, cfg, mut runtime) = setup("skydive-e2e-guardian-off");
    runtime.services = native_services(&fake.base_url);
    runtime.services["skydive"]["guardian"]["mode"] = json!("off");
    let mut client = connect_client(&runtime, &cfg, create_client_offer().await).await;
    send_event(
        &client,
        json!({"type":"input.text.append","event_id":"evt-g1","text":"stop","source":"typed"}),
    )
    .await;
    let accepted = next_json(&mut client.messages).await;
    assert_eq!(accepted["type"], "input.accepted");
    let started = next_json(&mut client.messages).await;
    assert_eq!(started["type"], "computer.safety.started");
    assert_eq!(started["check_id"], "chk-1");
    let finished = next_json(&mut client.messages).await;
    assert_eq!(finished["type"], "computer.safety.finished");
    assert_eq!(finished["outcome"], "allowed");
    let begin = next_json(&mut client.messages).await;
    assert_eq!(begin["updates"][0]["command"]["type"], "computer.stop");
    let ready = next_json(&mut client.messages).await;
    assert_eq!(ready["updates"][0]["op"], "ready");
    {
        let guard = fake.script.lock().unwrap_or_else(|e| e.into_inner());
        assert_eq!(guard.main_calls, 1);
        assert_eq!(guard.guardian_calls, 0, "off 不得调 Guardian");
        assert!(guard.guardian_bodies.is_empty());
        let body: Value = serde_json::from_str(&guard.main_bodies[0]).expect("主控请求体不是 JSON");
        assert_eq!(body["reasoning_effort"], "medium");
    }
    send_event(&client, json!({"type":"session.close","event_id":"evt-g2"})).await;
    let closed = next_json(&mut client.messages).await;
    assert_eq!(closed["type"], "session.closed");
    let _ = client.pc.close().await;
}
