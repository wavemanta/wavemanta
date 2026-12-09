//! 동결 기록(사전등록 0절 2.5항, 7항). 파일 해시와 커밋 해시를 묶고, 평가 단계는 모든 해시가 맞을 때만 돈다.
//!
//! 입력 시계열 파일의 해시는 넣지 않는다. 동결 시점에는 평가 값이 든 파일을 만들 수 없기 때문이다.
//! 입력은 튜닝 기록의 `input_fingerprint`(평가 구간 이전 행과 프레임 격자)로 묶는다.

use serde_json::{Value, json};

use crate::delta::sha256::sha256_hex;

/// 동결 기록에 묶는 입력 파일의 바이트 열.
pub struct FreezeInputs<'a> {
    pub prereg: &'a [u8],
    pub tuning: &'a [u8],
    pub schedules: &'a [u8],
    pub holidays: Option<&'a [u8]>,
}

/// 동결 기록을 만든다. `commit` 은 동결 시점의 커밋 해시다.
pub fn freeze_record(inp: &FreezeInputs, commit: &str) -> Value {
    let mut v = json!({
        "record": "freeze",
        "prereg_sha256": sha256_hex(inp.prereg),
        "tuning_record_sha256": sha256_hex(inp.tuning),
        "schedules_sha256": sha256_hex(inp.schedules),
        "commit": commit,
    });
    if let Some(h) = inp.holidays {
        v["holidays_sha256"] = json!(sha256_hex(h));
    }
    v
}

/// 동결 기록의 해시와 지금 파일들의 해시를 비교한다. 하나라도 다르거나 빠지면 거부한다.
pub fn verify(freeze: &Value, inp: &FreezeInputs) -> Result<(), String> {
    if freeze.get("record").and_then(|v| v.as_str()) != Some("freeze") {
        return Err("REJECT: no freeze record".into());
    }
    let mut checks: Vec<(&str, String)> = vec![
        ("prereg_sha256", sha256_hex(inp.prereg)),
        ("tuning_record_sha256", sha256_hex(inp.tuning)),
        ("schedules_sha256", sha256_hex(inp.schedules)),
    ];
    match (inp.holidays, freeze.get("holidays_sha256")) {
        (Some(h), Some(_)) => checks.push(("holidays_sha256", sha256_hex(h))),
        (None, None) => {}
        (Some(_), None) => {
            return Err(
                "REJECT: freeze record has no holidays hash, but a holiday file was given".into(),
            );
        }
        (None, Some(_)) => {
            return Err(
                "REJECT: freeze record has a holidays hash, but no holiday file was given".into(),
            );
        }
    }
    for (key, actual) in checks {
        match freeze.get(key).and_then(|v| v.as_str()) {
            None => return Err(format!("REJECT: freeze record lacks {key}")),
            Some(recorded) if recorded != actual => {
                return Err(format!(
                    "REJECT: {key} differs from the freeze record (recorded {recorded}, now {actual})"
                ));
            }
            _ => {}
        }
    }
    Ok(())
}
