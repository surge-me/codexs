//! 思考档位（`supported_reasoning_levels`）的官方顺序重排与全档位解锁（`experimental` 的子模块，TASK-254）。
//!
//! 官方顺序（verified）：`codex.exe` 内嵌 `gpt-6.3-astra` 目录为 `low, medium, high, xhigh, max, ultra, persistent`；
//! 桌面端 `app.asar` 的档位枚举为 `none, minimal, low, medium, high, xhigh, max, ultra` + `persistent`。
//! 桌面端滑块按数组顺序渲染，旧实现把缺失档位追加到末尾导致标签错位；这里统一按官方顺序重建。

use super::*;

/// 官方档位顺序（桌面端枚举 + `persistent`）。`ALL_EFFORTS` 仍是强制显示档位的 7 档契约值，不受影响。
#[rustfmt::skip]
pub(super) const EFFORT_ORDER: [&str; 9] = [
    "none", "minimal", "low", "medium", "high", "xhigh", "max", "ultra", "persistent",
];

/// 全档位解锁完成判据：`LEVEL_ORDER` 六档齐全，且 `EFFORT_ORDER` 内的已知档位按官方顺序出现、不重复（未知档位忽略）。
pub(super) fn all_levels_done(model: &Value) -> bool {
    let efforts = efforts_of(model);
    let mut seen = [false; EFFORT_ORDER.len()];
    let mut last: Option<usize> = None;
    for effort in &efforts {
        let Some(rank) = EFFORT_ORDER.iter().position(|e| *e == effort.as_str()) else {
            continue;
        };
        if seen[rank] || last.is_some_and(|prev| rank < prev) {
            return false;
        }
        seen[rank] = true;
        last = Some(rank);
    }
    LEVEL_ORDER.iter().all(|level| {
        EFFORT_ORDER
            .iter()
            .position(|e| e == level)
            .is_some_and(|rank| seen[rank])
    })
}

/// 按官方顺序重建档位数组：
/// - `EFFORT_ORDER` 内的档位按该顺序排列；已有条目原样保留（描述与附加字段不动），已知档位重复只留第一条；
/// - 缺的 `LEVEL_ORDER` 六档补 `{"effort", "description"}`（描述取 astra 模板，缺模板或描述为空串）；
/// - `none` / `minimal` / `persistent` 不补，只在原本就有时保留；
/// - 未知档位与缺字符串 `effort` 的条目按原相对顺序排在末尾。
pub(super) fn canonical_levels(current: &[Value], t: Option<&Tmpl>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::with_capacity(current.len().max(LEVEL_ORDER.len()));
    let mut used = vec![false; current.len()];
    for effort in EFFORT_ORDER {
        let found = current
            .iter()
            .enumerate()
            .find(|(i, level)| !used[*i] && level_effort(level) == Some(effort));
        match found {
            Some((i, level)) => {
                used[i] = true;
                out.push(level.clone());
            }
            None if LEVEL_ORDER.contains(&effort) => {
                let desc = t
                    .and_then(|x| x.descriptions.get(effort))
                    .map_or("", String::as_str);
                out.push(json!({"effort": effort, "description": desc}));
            }
            None => {}
        }
    }
    for (i, level) in current.iter().enumerate() {
        if used[i] {
            continue;
        }
        // 未用到的已知档位是重复项（丢弃）；未知档位与缺 effort 的条目保留原相对顺序。
        let known = level_effort(level).is_some_and(|e| EFFORT_ORDER.contains(&e));
        if !known {
            out.push(level.clone());
        }
    }
    out
}

pub(super) fn apply_levels(cfg: &CodexsConfig, on: bool, bin: Option<&Path>) -> Res<String> {
    let tmpl = on
        .then(|| locate_exe(cfg, bin).and_then(|e| extract_template(&e)))
        .transpose()?;
    let l = LabFeature::AllReasoningLevels.label();
    let t = tmpl.as_ref();
    apply_stateful(cfg, l, on, |c, s, e| levels_models(c, s, t, e))
}

fn restore_level(current: &[Value], effort: &str) -> Value {
    let found = current.iter().find(|l| level_effort(l) == Some(effort));
    let default = json!({"effort": effort, "description": ""});
    found.cloned().unwrap_or(default)
}

fn levels_models(c: &mut Value, s: &mut LabState, t: Option<&Tmpl>, on: bool) -> Res<Flags> {
    let models = models_mut(c)?;
    let total = models.len();
    let had = !s.all_levels_originals.is_empty();
    s.all_levels_enabled = Some(on);
    let (mut changed, mut count) = (0usize, 0usize);
    for model in models.iter_mut() {
        let Some(slug) = slug_of(model) else {
            continue;
        };
        if on {
            let efforts = efforts_of(model);
            let obj = obj_mut(model)?;
            let levels = ensure_levels(obj)?;
            let rebuilt = canonical_levels(levels.as_slice(), t);
            if rebuilt.as_slice() == levels.as_slice() {
                continue;
            }
            if let Entry::Vacant(e) = s.all_levels_originals.entry(slug) {
                e.insert(efforts);
            }
            *levels = rebuilt;
            changed += 1;
        } else if let Some(orig) = s.all_levels_originals.remove(&slug) {
            count += 1;
            let obj = obj_mut(model)?;
            let cur = obj
                .get("supported_reasoning_levels")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let lv: Vec<Value> = orig.iter().map(|e| restore_level(&cur, e)).collect();
            let before = obj.insert("supported_reasoning_levels".into(), Value::Array(lv));
            changed += usize::from(before.as_ref() != obj.get("supported_reasoning_levels"));
        }
    }
    let second = if on { total } else { count };
    Ok((changed, second, had))
}
