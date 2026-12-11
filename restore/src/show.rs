use std::process::ExitCode;

use restore_points::layout::{self, Layout};
use restore_points::list::{self, ROOT, Row};
use serde_json::json;
use solanum_common::words::t;

pub type Done = Result<ExitCode, String>;

pub fn rows() -> Result<Vec<Row>, String> {
    Layout::read()?;
    if !list::configured(ROOT) {
        return Err(t("Restore points aren't set up", &[]));
    }
    let mut rows = list::rows(&list::points(ROOT)?);
    rows.reverse();
    Ok(rows)
}

pub fn list(json: bool) -> Done {
    let rows = rows()?;
    let went_back = layout::went_back();
    if json {
        let points: Vec<_> = rows
            .iter()
            .map(|row| {
                json!({"number": row.number, "after": row.after, "date": row.date,
                    "kind": row.why.word(), "label": row.label(), "packages": row.packages})
            })
            .collect();
        println!("{}", json!({"went_back": went_back, "points": points}));
        return Ok(ExitCode::SUCCESS);
    }
    if let Some(number) = went_back {
        println!("{}", t("Restart to use restore point %d", &[&number]));
    }
    if rows.is_empty() {
        println!("{}", t("There are no restore points yet", &[]));
    }
    for row in &rows {
        println!("{}", row.line());
    }
    Ok(ExitCode::SUCCESS)
}
