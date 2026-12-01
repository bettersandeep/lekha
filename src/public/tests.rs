use super::*;

#[test]
fn public_database_has_each_limit() {
    assert_eq!(
        LIMITS,
        Limits {
            row_combinations: Some(100_000),
            result_rows: Some(1000),
            work: Some(WORK),
        }
    );
    assert_eq!(database().limits(), LIMITS);
    assert_eq!(Database::new().limits(), Limits::default());
}

/// Each script of the measurement fits one request.
#[test]
fn scripts_of_the_measurement_fit_one_request() {
    let kinds = measure::kinds();
    assert_eq!(kinds.len(), 17);
    for (kind, candidates) in &kinds {
        assert!(!candidates.is_empty(), "{kind}");
        for (label, sql) in candidates {
            assert!(
                sql.len() <= MAX_SCRIPT_BYTES,
                "{kind} {label}: {}",
                sql.len()
            );
        }
    }
}

/// The limit of 1,000 result rows counts the rows of the `SELECT` of an `INSERT`, so a script
/// makes a large table with one `INSERT` for each 1,000 rows.
#[test]
fn tables_of_the_measurement() {
    let mut db = database();
    assert_eq!(
        db.execute_script(&measure::build())
            .unwrap_err()
            .to_string(),
        "statement 4: the result has more than 1000 rows"
    );
    let mut db = database();
    assert!(db.execute_script(&measure::table(40)).is_ok());
    assert_eq!(
        db.execute("SELECT COUNT(*), MIN(a), MAX(a), COUNT(DISTINCT a) FROM t")
            .unwrap(),
        [[40_000, 0, 39_999, 40_000].map(crate::Value::Integer)]
    );
}

/// The measurement of `WORK`. It runs for minutes in a debug build, so it is not in the
/// default run. `cargo test --release --lib -- --ignored --nocapture measurement` prints it.
#[test]
#[ignore]
fn measurement() {
    println!("{}", measure::report(&[WORK]));
}
