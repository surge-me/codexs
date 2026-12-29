//! 合成 ChatGPT OAuth JWT（与旧 `local_backend.make_jwt` 同形）。
//!
//! 头 `alg=RS256, kid=fake-local`，签名段是占位串 `fake-signature-not-verified`；
//! 客户端不验签，只解码载荷读 `https://api.openai.com/auth` 里的账号与档位字段。

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::account::Account;
use crate::error::{CodexsError, Result};

/// 一年（秒）。
pub const DEFAULT_TTL_SECONDS: i64 = 365 * 24 * 3600;

pub fn b64url(data: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(data)
}

/// 生成 JWT；`iat` / `exp` 为 Unix 秒。
pub fn make_jwt(acct: &Account, iat: i64, exp: i64) -> String {
    let header = json!({"alg": "RS256", "typ": "JWT", "kid": "fake-local"});
    let payload = json!({
        "iss": "https://auth.openai.com",
        "aud": ["https://api.openai.com/v1"],
        "sub": acct.user_id,
        "iat": iat,
        "exp": exp,
        "email": acct.email,
        "https://api.openai.com/auth": {
            "chatgpt_account_id": acct.account_id,
            "chatgpt_user_id": acct.user_id,
            "user_id": acct.user_id,
            "chatgpt_account_user_id": acct.account_user_id,
            "chatgpt_plan_type": acct.plan_type,
            "chatgpt_account_is_fedramp": false,
            "chatgpt_compute_residency": "us",
            "chatgpt_account_structure": acct.structure,
        },
        "https://api.openai.com/profile": {"email": acct.email, "email_verified": true},
    });
    let h = b64url(header.to_string().as_bytes());
    let p = b64url(payload.to_string().as_bytes());
    let s = b64url(b"fake-signature-not-verified");
    format!("{h}.{p}.{s}")
}

/// 以当前时间生成 JWT（`exp = now + 365 天`）。
pub fn make_jwt_now(acct: &Account, now: DateTime<Utc>) -> String {
    let iat = now.timestamp();
    make_jwt(acct, iat, iat + DEFAULT_TTL_SECONDS)
}

/// 解码 JWT 的载荷段（不验签）。用于 `codexs doctor` 比对 auth.json 与账号档案。
pub fn decode_claims(token: &str) -> Result<Value> {
    let mut parts = token.split('.');
    let (_h, p) = match (parts.next(), parts.next()) {
        (Some(h), Some(p)) => (h, p),
        _ => return Err(CodexsError::Message("JWT 段数不足".into())),
    };
    let bytes = URL_SAFE_NO_PAD
        .decode(p)
        .map_err(|e| CodexsError::Message(format!("JWT 载荷不是合法 base64url：{e}")))?;
    serde_json::from_slice(&bytes)
        .map_err(|e| CodexsError::Message(format!("JWT 载荷不是合法 JSON：{e}")))
}

/// 从 JWT 载荷取 `chatgpt_plan_type`。
pub fn claim_plan(claims: &Value) -> Option<String> {
    claims
        .get("https://api.openai.com/auth")?
        .get("chatgpt_plan_type")?
        .as_str()
        .map(str::to_string)
}

/// 从 JWT 载荷取 `chatgpt_account_id`。
pub fn claim_account_id(claims: &Value) -> Option<String> {
    claims
        .get("https://api.openai.com/auth")?
        .get("chatgpt_account_id")?
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_account() -> Account {
        Account {
            account_id: "acc-123".to_string(),
            user_id: "user-456".to_string(),
            account_user_id: "acc-user-789".to_string(),
            email: "tester@example.test".to_string(),
            plan_type: "pro".to_string(),
            structure: "personal".to_string(),
            name: "Tester".to_string(),
        }
    }

    #[test]
    fn make_jwt_has_three_segments_and_claims() {
        let acct = sample_account();
        let token = make_jwt(&acct, 1_700_000_000, 1_700_000_100);
        let parts: Vec<&str> = token.split('.').collect();
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| !p.is_empty()));

        let header_bytes = URL_SAFE_NO_PAD.decode(parts[0]).unwrap();
        let header: Value = serde_json::from_slice(&header_bytes).unwrap();
        assert_eq!(header["alg"], "RS256");
        assert_eq!(header["typ"], "JWT");
        assert_eq!(header["kid"], "fake-local");
        assert_eq!(parts[2], b64url(b"fake-signature-not-verified"));

        let claims = decode_claims(&token).unwrap();
        let auth = &claims["https://api.openai.com/auth"];
        assert_eq!(auth["chatgpt_plan_type"], "pro");
        assert_eq!(auth["chatgpt_account_id"], "acc-123");
        assert_eq!(auth["chatgpt_user_id"], "user-456");
        assert_eq!(auth["chatgpt_account_user_id"], "acc-user-789");
        assert_eq!(auth["chatgpt_account_structure"], "personal");
        assert_eq!(auth["chatgpt_account_is_fedramp"].as_bool(), Some(false));
        assert_eq!(claims["iss"], "https://auth.openai.com");
        assert_eq!(claims["sub"], "user-456");
        assert_eq!(claims["email"], "tester@example.test");
        assert_eq!(claims["iat"].as_i64(), Some(1_700_000_000));
        assert_eq!(claims["exp"].as_i64(), Some(1_700_000_100));
        assert_eq!(claims["aud"][0], "https://api.openai.com/v1");
        assert_eq!(
            claims["https://api.openai.com/profile"]["email_verified"].as_bool(),
            Some(true)
        );
    }

    #[test]
    fn claim_accessors_read_auth_block() {
        let acct = sample_account();
        let claims = decode_claims(&make_jwt(&acct, 1, 2)).unwrap();
        assert_eq!(claim_plan(&claims).as_deref(), Some("pro"));
        assert_eq!(claim_account_id(&claims).as_deref(), Some("acc-123"));

        let empty = json!({});
        assert_eq!(claim_plan(&empty), None);
        assert_eq!(claim_account_id(&empty), None);

        let wrong_type = json!({
            "https://api.openai.com/auth": {
                "chatgpt_plan_type": 1,
                "chatgpt_account_id": true
            }
        });
        assert_eq!(claim_plan(&wrong_type), None);
        assert_eq!(claim_account_id(&wrong_type), None);
    }

    #[test]
    fn decode_claims_rejects_malformed_tokens() {
        let err = decode_claims("onlyone").unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Message(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("段数不足"), "unexpected message: {msg}");

        let err = decode_claims("h.@@@").unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Message(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("base64url"), "unexpected message: {msg}");

        let bad_json = format!("h.{}", b64url(b"not-json"));
        let err = decode_claims(&bad_json).unwrap_err();
        let msg = err.to_string();
        assert!(
            matches!(err, CodexsError::Message(_)),
            "unexpected error: {msg}"
        );
        assert!(msg.contains("JSON"), "unexpected message: {msg}");
    }

    #[test]
    fn make_jwt_now_uses_default_ttl() {
        let acct = sample_account();
        let now: DateTime<Utc> = DateTime::from_timestamp(1_750_000_000, 0).unwrap();
        let claims = decode_claims(&make_jwt_now(&acct, now)).unwrap();
        assert_eq!(claims["iat"].as_i64(), Some(1_750_000_000));
        assert_eq!(
            claims["exp"].as_i64(),
            Some(1_750_000_000 + DEFAULT_TTL_SECONDS)
        );
        assert_eq!(DEFAULT_TTL_SECONDS, 365 * 24 * 3600);
    }

    #[test]
    fn b64url_is_unpadded_urlsafe() {
        assert_eq!(b64url(b"hello"), "aGVsbG8");
        let encoded = b64url(&[0xfb, 0xff]);
        assert!(!encoded.contains('='));
        assert!(!encoded.contains('+'));
        assert!(!encoded.contains('/'));
        assert_eq!(encoded, "-_8");
    }
}
