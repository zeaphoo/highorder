//! Running declared `Migration`s (`docs/hola/migration.md`).
//!
//! The compiler lowers each migration to a synthetic Program which processes
//! one batch: `pending` → body for each row. This module is the platform loop
//! (`pending` until empty), the pause and the bookkeeping.

use std::collections::BTreeMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hola_bytecode::shared::Shared;
use hola_bytecode::value::{Object, Value};
use hola_compiler::compile_sources;
use hola_system::{ConsoleHost, MemoryConsole};

use crate::app::App;

const BOOKKEEPING: &str = "_ho_migrations";

/// What one migration did in this run.
#[derive(Debug, Clone)]
pub struct MigrationReport {
    pub name: String,
    pub rows: usize,
    pub failed: usize,
    pub failed_ids: Vec<String>,
    pub skipped: bool,
    pub baseline: bool,
}

/// Run every declared migration against `store`, in `name` order.
///
/// Returns the updated store and one report per migration. A migration already
/// in the bookkeeping table is skipped; an empty store with no bookkeeping gets
/// the current schema as its baseline instead of replaying old migrations.
pub async fn run_migrations(
    inputs: &[(String, String)],
    store: &mut BTreeMap<String, Value>,
) -> Result<Vec<MigrationReport>, String> {
    let registry = crate::functions::standard();
    let compiled =
        compile_sources(inputs, &registry).map_err(|error| error.render_sources(inputs))?;

    run_migrations_compiled(&compiled, store).await
}

/// Run migrations which are already compiled.
///
/// This is the `.hob` v2 path: the artifact carries the units, so no source is
/// recompiled after it was built.
pub async fn run_migrations_compiled(
    compiled: &hola_compiler::CompiledFile,
    store: &mut BTreeMap<String, Value>,
) -> Result<Vec<MigrationReport>, String> {
    let mut reports = Vec::new();
    let mut book = bookkeeping(store);
    let baseline = book.is_empty()
        && compiled
            .migrations
            .iter()
            .all(|migration| !store.contains_key(&migration.table));

    if baseline {
        for migration in &compiled.migrations {
            mark(&mut book, &migration.name, 0, true);
            reports.push(MigrationReport {
                name: migration.name.clone(),
                rows: 0,
                failed: 0,
                failed_ids: Vec::new(),
                skipped: true,
                baseline: true,
            });
        }
        store.insert(BOOKKEEPING.to_owned(), Value::object(book));
        return Ok(reports);
    }

    for migration in &compiled.migrations {
        if book.contains_key(&migration.name) {
            reports.push(MigrationReport {
                name: migration.name.clone(),
                rows: 0,
                failed: 0,
                failed_ids: Vec::new(),
                skipped: true,
                baseline: false,
            });
            continue;
        }

        let console = Shared::new(MemoryConsole::new());
        let app = App::from_file(compiled.clone(), Some(&migration.program), |context| {
            ConsoleHost::new(console).install(context);
        })
        .map_err(|error| format!("{}: {error}", migration.name))?;

        let mut rows = 0;
        let mut failed = 0;
        let mut failed_ids = Vec::new();
        loop {
            let before = store.clone();
            let (value, next) = app
                .execute_with_store(store, [])
                .map_err(|error| format!("{}: {error}", migration.name))?;
            *store = next;

            let batch = value.as_vec().map(|rows| rows.len()).unwrap_or_default();
            rows += batch;
            if batch == 0 {
                break;
            }
            if *store == before {
                failed = batch;
                failed_ids = value
                    .as_vec()
                    .map(|rows| {
                        rows.iter()
                            .filter_map(|row| {
                                row.as_object()
                                    .and_then(|object| object.get("_id").cloned())
                                    .map(|id| id.to_string())
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                break;
            }

            if migration.pause_ms > 0 {
                tokio::time::sleep(Duration::from_millis(migration.pause_ms)).await;
            }
        }

        mark(&mut book, &migration.name, rows, false);
        store.insert(BOOKKEEPING.to_owned(), Value::object(book.clone()));
        reports.push(MigrationReport {
            name: migration.name.clone(),
            rows,
            failed,
            failed_ids,
            skipped: false,
            baseline: false,
        });
    }

    Ok(reports)
}

fn bookkeeping(store: &BTreeMap<String, Value>) -> Object {
    store
        .get(BOOKKEEPING)
        .and_then(|value| value.as_object().map(|object| object.clone()))
        .unwrap_or_default()
}

fn mark(book: &mut Object, name: &str, rows: usize, baseline: bool) {
    let mut entry = Object::new();
    entry.insert("rows", Value::integer(rows as i64));
    entry.insert(
        "finished_at",
        Value::integer(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_secs() as i64)
                .unwrap_or(0),
        ),
    );
    entry.insert("baseline", Value::bool(baseline));
    book.insert(name, Value::object(entry));
}

/// Render reports for `highorder migrate`.
pub fn render(reports: &[MigrationReport]) -> String {
    let mut output = String::new();
    for report in reports {
        if report.baseline {
            output.push_str(&format!("{:<32} baseline\n", report.name));
        } else if report.skipped {
            output.push_str(&format!("{:<32} skipped\n", report.name));
        } else if report.failed > 0 {
            output.push_str(&format!(
                "{:<32} done     rows={} failed={}\n",
                report.name, report.rows, report.failed
            ));
            for id in &report.failed_ids {
                output.push_str(&format!("  failed: {id}\n"));
            }
        } else {
            output.push_str(&format!(
                "{:<32} done     rows={}\n",
                report.name, report.rows
            ));
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> Vec<(String, String)> {
        vec![(
            "migrations.hola".to_owned(),
            r#"
Store {
    Schema {
        name: "todo"
        Property { name: "assignee" data_type: "string" }
    }
}

Migration {
    name: "001-rename-owner"
    pending: Query {
        from: "object.todo"
        filter: {{ it.assignee == null && it.owner != null }}
    }
    UpdateObject {
        name: "object.todo"
        object_id: {{ it._id }}
        value: { assignee: {{ it.owner }} }
        unset: ["owner"]
    }
}
"#
            .to_owned(),
        )]
    }

    fn row(owner: &str) -> Value {
        let mut object = Object::new();
        object.insert("_id", Value::integer(0));
        object.insert("owner", Value::string(owner));
        object.insert("assignee", Value::null());
        Value::vec(vec![Value::object(object)])
    }

    #[tokio::test]
    async fn one_pass_moves_the_old_field_to_the_new_one() {
        let mut store = BTreeMap::new();
        store.insert("object.todo".to_owned(), row("u1"));

        let reports = run_migrations(&source(), &mut store).await.unwrap();
        assert_eq!(reports.len(), 1);
        assert_eq!(reports[0].rows, 1);

        let rows = store.get("object.todo").unwrap();
        let first = rows.as_vec().unwrap().first().unwrap().clone();
        let first = first.as_object().unwrap();
        assert_eq!(
            first
                .get("assignee")
                .and_then(|value| value.as_string().map(|value| value.as_str().to_owned())),
            Some("u1".to_owned())
        );
        assert!(first.get("owner").is_none());
    }

    #[tokio::test]
    async fn a_second_run_is_skipped() {
        let mut store = BTreeMap::new();
        store.insert("object.todo".to_owned(), row("u1"));

        run_migrations(&source(), &mut store).await.unwrap();
        let reports = run_migrations(&source(), &mut store).await.unwrap();

        assert!(reports[0].skipped);
        assert!(!reports[0].baseline);
    }

    #[tokio::test]
    async fn a_body_failure_is_reported_and_left_pending() {
        let inputs = vec![(
            "migrations.hola".to_owned(),
            r#"
Store {
    Schema {
        name: "todo"
        Property { name: "assignee" data_type: "string" }
    }
}

Migration {
    name: "001-bad-update"
    pending: Query { from: "object.todo" filter: {{ it._id == 0 }} }
    on_error: ConsoleOut { text: "skip" }
    UpdateObject {
        name: "object.todo"
        object_id: 99
        value: { assignee: "x" }
    }
}
"#
            .to_owned(),
        )];

        let mut store = BTreeMap::new();
        store.insert("object.todo".to_owned(), row("u1"));

        let reports = run_migrations(&inputs, &mut store).await.unwrap();

        assert_eq!(reports[0].failed, 1);
        assert_eq!(reports[0].failed_ids, vec!["0".to_owned()]);
        assert!(store.get("object.todo").unwrap().as_vec().unwrap()[0]
            .as_object()
            .unwrap()
            .get("owner")
            .is_some());
    }

    #[tokio::test]
    async fn an_empty_store_is_baselined() {
        let mut store = BTreeMap::new();
        let reports = run_migrations(&source(), &mut store).await.unwrap();

        assert!(reports[0].baseline);
        assert!(store.contains_key(BOOKKEEPING));
    }
}
