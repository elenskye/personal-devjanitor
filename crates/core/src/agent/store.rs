//! The Agent's part of `app.db` (migration v2): the one conversation (turns and cards as JSON rows, in
//! the order they were first written), the rules added from rule cards, the edited SKILL.
//! Never the Key (`key`).

use super::types::{AgentCard, AgentRule, AgentTurn, CardState, ItemState, TurnState};
use crate::clean::{rules, AgentClean};
use crate::error::Result;
use rusqlite::{params, Connection, OptionalExtension};

/// The conversation as it was left. A turn or card still running when the app went away ends
/// stopped / failed (nothing runs after a restart).
pub fn load(conn: &Connection) -> Result<(Vec<AgentTurn>, Vec<AgentCard>)> {
    let mut turns: Vec<AgentTurn> = Vec::new();
    let mut st = conn.prepare("SELECT body FROM agent_turns ORDER BY rowid")?;
    for body in st.query_map([], |r| r.get::<_, String>(0))? {
        // a row this build can't read is skipped, not fatal
        if let Ok(mut t) = serde_json::from_str::<AgentTurn>(&body?) {
            if t.state == TurnState::Running {
                t.state = TurnState::Stopped;
            }
            turns.push(t);
        }
    }
    let mut cards: Vec<AgentCard> = Vec::new();
    let mut st = conn.prepare("SELECT body FROM agent_cards ORDER BY rowid")?;
    for body in st.query_map([], |r| r.get::<_, String>(0))? {
        if let Ok(mut c) = serde_json::from_str::<AgentCard>(&body?) {
            if c.state == CardState::Running {
                c.state = CardState::Failed;
                if let super::types::CardBody::Move(m) = &mut c.body {
                    m.resume = true;
                    m.detail = Some("App 关了，没搬完：点 RETRY 接着搬".into());
                }
                if let super::types::CardBody::Trash(t) = &mut c.body {
                    for i in t.items.iter_mut().filter(|i| i.state == ItemState::Moving) {
                        i.state = ItemState::Failed;
                        i.detail = Some("App 关了，没移完".into());
                    }
                }
            }
            cards.push(c);
        }
    }
    Ok((turns, cards))
}

/// Writes a turn (insert, or update in place: its position stays).
pub fn save_turn(conn: &Connection, t: &AgentTurn) -> Result<()> {
    conn.execute(
        "INSERT INTO agent_turns(id, body) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        params![t.id, serde_json::to_string(t)?],
    )?;
    Ok(())
}

pub fn save_card(conn: &Connection, c: &AgentCard) -> Result<()> {
    conn.execute(
        "INSERT INTO agent_cards(id, body) VALUES (?1, ?2) ON CONFLICT(id) DO UPDATE SET body = excluded.body",
        params![c.id, serde_json::to_string(c)?],
    )?;
    Ok(())
}

/// CLEAR: the old conversation is gone.
pub fn clear(conn: &Connection) -> Result<()> {
    conn.execute_batch("DELETE FROM agent_turns; DELETE FROM agent_cards;")?;
    Ok(())
}

pub fn rules(conn: &Connection) -> Result<Vec<AgentRule>> {
    let mut st = conn
        .prepare("SELECT id, name, pattern, rebuild, default_on, added_at FROM agent_rules ORDER BY added_at, rowid")?;
    let rows = st.query_map([], |r| {
        Ok(AgentRule {
            id: r.get(0)?,
            name: r.get(1)?,
            pattern: r.get(2)?,
            rebuild: r.get(3)?,
            default_on: r.get::<_, i64>(4)? != 0,
            added_at: r.get(5)?,
        })
    })?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn add_rule(conn: &Connection, r: &AgentRule) -> Result<()> {
    conn.execute(
        "INSERT INTO agent_rules(id, name, pattern, rebuild, default_on, added_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![r.id, r.name, r.pattern, r.rebuild, i64::from(r.default_on), r.added_at],
    )?;
    Ok(())
}

/// Whether it was there.
pub fn remove_rule(conn: &Connection, id: &str) -> Result<bool> {
    Ok(conn.execute("DELETE FROM agent_rules WHERE id = ?1", [id])? > 0)
}

/// The edited SKILL; None = the default.
pub fn skill(conn: &Connection) -> Result<Option<String>> {
    Ok(conn.query_row("SELECT value FROM agent_kv WHERE key = 'skill'", [], |r| r.get(0)).optional()?)
}

pub fn set_skill(conn: &Connection, text: Option<&str>) -> Result<()> {
    match text {
        Some(t) => conn.execute(
            "INSERT INTO agent_kv(key, value) VALUES ('skill', ?1) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [t],
        )?,
        None => conn.execute("DELETE FROM agent_kv WHERE key = 'skill'", [])?,
    };
    Ok(())
}

/// The rules as one-click cleaning takes them (group 'agent', `CleanRule.id` = `agent:<id>`).
pub fn cleans(rules: &[AgentRule]) -> Vec<AgentClean> {
    rules
        .iter()
        .map(|r| AgentClean { rule: rules::agent_rule(&r.id, &r.name, &r.pattern), default_on: r.default_on })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::types::*;

    fn turn(id: &str, state: TurnState) -> AgentTurn {
        AgentTurn {
            id: id.into(),
            ask: Some("q".into()),
            context: None,
            from_card: None,
            at: 1,
            steps: vec![],
            answer: String::new(),
            sources: Vec::new(),
            tally: None,
            card_ids: vec![],
            state,
            error: None,
            took_ms: 0,
        }
    }

    #[test]
    fn conversation_round_trips_in_order() {
        let db = crate::db::open_in_memory().unwrap();
        save_turn(&db, &turn("t2", TurnState::Done)).unwrap();
        save_turn(&db, &turn("t1", TurnState::Running)).unwrap();
        let mut t = turn("t2", TurnState::Done);
        t.answer = "改了".into();
        save_turn(&db, &t).unwrap(); // update keeps its place
        let card = AgentCard {
            id: "c1".into(),
            turn_id: "t1".into(),
            state: CardState::Running,
            at: 2,
            body: CardBody::Ask(AskBody { question: "?".into(), detail: None, options: vec![], answer: None }),
        };
        save_card(&db, &card).unwrap();
        let (turns, cards) = load(&db).unwrap();
        assert_eq!(turns.iter().map(|t| t.id.as_str()).collect::<Vec<_>>(), ["t2", "t1"]);
        assert_eq!(turns[0].answer, "改了");
        assert_eq!(turns[1].state, TurnState::Stopped);
        assert_eq!(cards[0].state, CardState::Failed);
        clear(&db).unwrap();
        assert_eq!(load(&db).unwrap(), (vec![], vec![]));
    }

    #[test]
    fn rules_and_skill() {
        let db = crate::db::open_in_memory().unwrap();
        let r = AgentRule {
            id: "r1".into(),
            name: "Turborepo 的缓存".into(),
            pattern: r"Projects\*\.turbo".into(),
            rebuild: "下次 build 自己生成".into(),
            default_on: true,
            added_at: 5,
        };
        add_rule(&db, &r).unwrap();
        assert_eq!(rules(&db).unwrap(), std::slice::from_ref(&r));
        let c = cleans(&[r]);
        assert_eq!((c[0].rule.id, c[0].default_on), ("agent:r1", true));
        assert!(remove_rule(&db, "r1").unwrap() && !remove_rule(&db, "r1").unwrap());
        assert_eq!(skill(&db).unwrap(), None);
        set_skill(&db, Some("你好")).unwrap();
        set_skill(&db, Some("再改")).unwrap();
        assert_eq!(skill(&db).unwrap().as_deref(), Some("再改"));
        set_skill(&db, None).unwrap();
        assert_eq!(skill(&db).unwrap(), None);
    }
}
