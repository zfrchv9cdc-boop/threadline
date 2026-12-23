//! Used by the tests only: runs engine calls given as JSON lines, `["name", argument, ...]`, and answers each on its own line.

use serde_json::{Value, json};
use std::io::{self, BufRead};
use threadline::engine::{Ask, Brain, Engine, Near, Say, has_secret, now, permanent};
use threadline::wording::correcting;

struct Given(Near);
impl Brain for Given {
    fn similar(&self, _: &str) -> Option<Near> {
        Some(self.0.clone())
    }
    fn correction(&self, _: &str, plain: bool) -> bool {
        plain
    }
}

fn near(v: &Value) -> Option<Near> {
    Some(
        v.as_object()?
            .iter()
            .filter_map(|(k, n)| Some((k.clone(), n.as_f64()?)))
            .collect(),
    )
}

fn words(v: &Value) -> Vec<String> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| Some(x.as_str()?.to_owned()))
        .collect()
}

fn call(e: &Engine, c: &Value) -> Result<Value, String> {
    let a = |i: usize| c[i].as_str().unwrap_or("");
    let o = &c[2];
    let text = |k: &str| o[k].as_str().unwrap_or("").to_owned();
    let say = Say {
        you: o["by"] == "you",
        session: text("session"),
        evidence: text("evidence"),
        quote: text("quote"),
        now: o["now"].as_i64(),
    };
    Ok(match a(0) {
        "load" => e.load()?,
        "sync" => json!(e.sync(
            c[1]["ended"].as_str().unwrap_or(""),
            c[1]["now"].as_i64().unwrap_or_else(now)
        )?),
        "confirm" => e.confirm(a(1), &say)?.into(),
        "refute" => e.refute(a(1), &say)?.into(),
        "retire" => e.retire(a(1), &say)?.into(),
        "undo" => e.undo(a(1))?.into(),
        "restore" => e.restore(a(1))?.into(),
        "recheck" => e.recheck(a(1), &[])?.into(),
        "pin" => e.pin(a(1), c[2] != false)?.into(),
        "purge" => json!(e.purge(a(1))?),
        "save" => e.save(&c[1])?.into(),
        "explain" => e.explain(a(1), a(2), a(3), &words(&c[4]))?.into(),
        "dismiss" => json!(e.dismiss(a(1))?),
        "verifyQuote" => e.verify_quote(a(1), a(2), None).into(),
        "hasSecret" => has_secret(a(1)).into(),
        "correcting" => correcting(a(1)).into(),
        "permanent" => permanent(&c[1]).into(),
        "recall" => {
            let ask = Ask {
                cwd: &text("cwd"),
                skip: &[],
                since: 0,
                unverified: o["unverified"] == true,
                limit: o["limit"].as_u64().unwrap_or(3) as usize,
                near: near(&o["meaning"]),
            };
            e.recall(a(1), &ask)?
                .into_iter()
                .map(|(slug, r)| json!({ "slug": slug, "r": r }))
                .collect()
        }
        "hook" => e
            .hook(
                &c[1],
                near(&c[2]).map(Given).as_ref().map(|g| g as &dyn Brain),
            )?
            .into(),
        other => return Err(format!("Unknown call: {other}")),
    })
}

fn main() -> Result<(), String> {
    let engine = Engine::new()?;
    for line in io::stdin().lock().lines() {
        let line = line.map_err(|e| e.to_string())?;
        let c = serde_json::from_str(&line).map_err(|e| e.to_string())?;
        println!(
            "{}",
            call(&engine, &c)
                .map_or_else(|error| json!({ "error": error }), |ok| json!({ "ok": ok }))
        );
    }
    Ok(())
}
