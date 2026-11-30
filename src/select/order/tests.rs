use super::super::testing::check;

/// The statements that make the tables of the measurements of the section `mod order`.
const TABLES: [(&str, &str); 5] = [
    ("CREATE TABLE o(a INTEGER, b INTEGER)", ""),
    (
        "INSERT INTO o VALUES(2, 1),(NULL, 2),(1.5, 3),(1, 4),(3, 5),(NULL, 6),(2, 7)",
        "",
    ),
    ("CREATE TABLE emp(a INTEGER)", ""),
    ("CREATE TABLE ot(s TEXT, a INTEGER)", ""),
    ("INSERT INTO ot VALUES('b', 1),('a', 2)", ""),
];

/// Checks each statement against its result, on the tables of `TABLES`.
fn on_tables(cases: &[(&str, &str)]) {
    let mut all = TABLES.to_vec();
    all.extend_from_slice(cases);
    check(&all);
}

// The expected rows of this module follow the measurements of SQLite 3.46.1 in the sections
// `mod order`, `terms` and `sort` of `docs/sqlite-measurements.md`, in the order of SQLite,
// except where a comment says that SQLite gives a result.
#[test]
fn order_by_sorts_the_rows_by_its_terms() {
    let ascending = "NULL,2 | NULL,6 | 1,4 | 1.5,3 | 2,1 | 2,7 | 3,5";
    on_tables(&[
        ("SELECT a, b FROM o ORDER BY 1", ascending),
        ("SELECT a, b FROM o ORDER BY 1 ASC", ascending),
        ("select a, b from o order by 1 asc", ascending),
        (
            "SELECT a, b FROM o ORDER BY 1 DESC",
            "3,5 | 2,1 | 2,7 | 1.5,3 | 1,4 | NULL,2 | NULL,6",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1, 2 DESC",
            "NULL,6 | NULL,2 | 1,4 | 1.5,3 | 2,7 | 2,1 | 3,5",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1 DESC, 2 DESC",
            "3,5 | 2,7 | 2,1 | 1.5,3 | 1,4 | NULL,6 | NULL,2",
        ),
        (
            "SELECT b, a FROM o ORDER BY 2, 1",
            "2,NULL | 6,NULL | 4,1 | 3,1.5 | 1,2 | 7,2 | 5,3",
        ),
        // A term two times: the first one decides.
        ("SELECT a, b FROM o ORDER BY 1, 1 DESC", ascending),
        (
            "SELECT a FROM o WHERE a > 1 ORDER BY 1 DESC",
            "3 | 2 | 2 | 1.5",
        ),
        ("SELECT b FROM o WHERE 0 ORDER BY 1", ""),
        ("SELECT a FROM emp ORDER BY 1", ""),
        // A text value in a column that is no term.
        ("SELECT s, a FROM ot ORDER BY 2 DESC", "'a',2 | 'b',1"),
    ]);
}

#[test]
fn integer_and_real_number_compare_by_their_exact_numbers() {
    check(&[
        ("CREATE TABLE ob(a INTEGER, b INTEGER)", ""),
        (
            "INSERT INTO ob VALUES(9007199254740993, 1),(9007199254740992, 2),\
             (9007199254740992, 3)",
            "",
        ),
        // The row 3 has the real number 9007199254740992.0, which is equal to the integer of
        // the row 2 and below the integer of the row 1. Two equal rows keep their order.
        (
            "SELECT CASE WHEN b = 3 THEN CAST(a AS REAL) + 1 ELSE a END, b FROM ob ORDER BY 1",
            "9007199254740992,2 | 9007199254740992.0,3 | 9007199254740993,1",
        ),
        (
            "SELECT CASE WHEN b = 3 THEN CAST(a AS REAL) + 1 ELSE a END, b FROM ob \
             ORDER BY 1 DESC",
            "9007199254740993,1 | 9007199254740992,2 | 9007199254740992.0,3",
        ),
    ]);
}

#[test]
fn sort_is_after_distinct_group_by_and_having() {
    on_tables(&[
        (
            "SELECT DISTINCT a FROM o ORDER BY 1 DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT a FROM o GROUP BY a ORDER BY 1 DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT a FROM o GROUP BY a HAVING a > 1 ORDER BY 1",
            "1.5 | 2 | 3",
        ),
        ("SELECT COUNT(*), MAX(a) FROM o ORDER BY 1", "7,3"),
    ]);
}

#[test]
fn select_without_from_has_an_order_by() {
    let out_of_range = "error: ORDER BY term 1 out of range - should be between 1 and 1";
    check(&[
        ("SELECT 1 ORDER BY 1", "1"),
        ("SELECT 3, 2 ORDER BY 2 DESC, 1", "3,2"),
        ("SELECT 1 AS x ORDER BY 1 ASC", "1"),
        ("SELECT COUNT(*) ORDER BY 1", "1"),
        ("SELECT 1 ORDER BY 2", out_of_range),
        ("SELECT 1 ORDER BY 0", out_of_range),
        (
            "SELECT 1 ORDER BY 1 LIMIT",
            "error: unexpected end of the statement",
        ),
        // The error of an item comes first.
        (
            "SELECT 1 + ORDER BY 1",
            "error: unsupported syntax at Word(\"ORDER\")",
        ),
    ]);
}

// SQLite 3.46.1 gives "1st ORDER BY term out of range - should be between 1 and 1", and
// "2nd" for the second term. The text here has the number of the term.
#[test]
fn number_that_is_no_result_column_is_an_error() {
    let first = "error: ORDER BY term 1 out of range - should be between 1 and 1";
    on_tables(&[
        ("SELECT a FROM o ORDER BY 0", first),
        ("SELECT a FROM o ORDER BY 2", first),
        (
            "SELECT a, b FROM o ORDER BY 1, 3",
            "error: ORDER BY term 2 out of range - should be between 1 and 2",
        ),
        ("SELECT a FROM emp ORDER BY 2", first),
        ("SELECT a FROM emp ORDER BY 0", first),
        ("SELECT a FROM o WHERE 0 ORDER BY 2", first),
        ("SELECT COUNT(*) FROM o ORDER BY 2", first),
        ("SELECT a FROM o GROUP BY a ORDER BY 2", first),
        // A `*` counts each of its columns.
        (
            "SELECT * FROM o ORDER BY 3",
            "error: ORDER BY term 1 out of range - should be between 1 and 2",
        ),
    ]);
}

#[test]
fn forms_that_sqlite_runs_are_errors() {
    let term = "error: an ORDER BY term that is not the number of a result column is not \
                supported";
    let collate = "error: unsupported syntax at Word(\"COLLATE\")";
    let distinct = "error: an ORDER BY term that is not a result column is not supported in a \
                    SELECT DISTINCT";
    on_tables(&[
        // SQLite sorts the rows for each one up to `LIMIT`.
        ("SELECT a FROM o ORDER BY a COLLATE BINARY", collate),
        (
            "SELECT a AS z FROM o ORDER BY z + 1",
            "error: no such column: z",
        ),
        ("SELECT DISTINCT a FROM o ORDER BY b", distinct),
        ("SELECT DISTINCT a FROM o ORDER BY a + 1", distinct),
        (
            "SELECT COUNT(*) FROM o ORDER BY a",
            "error: a column outside an aggregate function is not supported in a SELECT with \
             an aggregate function",
        ),
        ("SELECT a FROM o ORDER BY 1 COLLATE BINARY", collate),
        (
            "SELECT a FROM o GROUP BY a ORDER BY b",
            "error: a column that is not in the GROUP BY is not supported",
        ),
        (
            "SELECT a FROM o ORDER BY a COLLATE NOCASE DESC NULLS FIRST",
            collate,
        ),
        // Ticket #205: the first one of two rows that are equal in the term, as in SQLite.
        ("SELECT a, b FROM o ORDER BY 1 LIMIT 1", "NULL,2"),
        // A text value in the column of a term. SQLite gives `a` before `b`.
        (
            "SELECT s, a FROM ot ORDER BY 1",
            "error: ORDER BY on a column with a text value is not supported",
        ),
        (
            "SELECT s, a FROM ot ORDER BY 2, 1",
            "error: ORDER BY on a column with a text value is not supported",
        ),
        // SQLite gives an error for the rest.
        ("SELECT a FROM o ORDER BY -1", term),
        (
            "SELECT a FROM o ORDER BY",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM o ORDER 1",
            "error: unsupported syntax at Integer(1)",
        ),
        (
            "SELECT a FROM o ORDER BY 1,",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM o ORDER BY 1 ASC DESC",
            "error: unsupported syntax at Word(\"DESC\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 WHERE a > 1",
            "error: unsupported syntax at Word(\"WHERE\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 GROUP BY a",
            "error: unsupported syntax at Word(\"GROUP\")",
        ),
        (
            "SELECT 1 FROM o ORDER BY 1 OFFSET 1",
            "error: unsupported syntax at Word(\"OFFSET\")",
        ),
    ]);
}

// Ticket #154. The rows are those of SQLite 3.46.1, in its order.
#[test]
fn order_by_term_is_a_number_an_alias_or_an_expression() {
    let descending = "7 | 6 | 5 | 4 | 3 | 2 | 1";
    let table = "1 | 2 | 3 | 4 | 5 | 6 | 7";
    let by_a = "2 | 6 | 4 | 3 | 1 | 7 | 5";
    let negated = "1,-1 | 2,-2 | 3,-3 | 4,-4 | 5,-5 | 6,-6 | 7,-7";
    on_tables(&[
        // A column and each other expression, also one that is no result column.
        ("SELECT b FROM o ORDER BY a, b", by_a),
        (
            "SELECT b FROM o ORDER BY a DESC, b DESC",
            "5 | 7 | 1 | 3 | 4 | 6 | 2",
        ),
        (
            "SELECT a FROM o ORDER BY b",
            "2 | NULL | 1.5 | 1 | 3 | NULL | 2",
        ),
        (
            "SELECT b FROM o ORDER BY a + b, b",
            "2 | 6 | 1 | 3 | 4 | 5 | 7",
        ),
        ("SELECT b FROM o ORDER BY - b", descending),
        ("SELECT b FROM o ORDER BY o.b DESC", descending),
        (
            "SELECT b FROM o ORDER BY a IS NULL, a, b",
            "4 | 3 | 1 | 7 | 5 | 2 | 6",
        ),
        (
            "SELECT a FROM o ORDER BY (SELECT 1), b",
            "2 | NULL | 1.5 | 1 | 3 | NULL | 2",
        ),
        (
            "SELECT * FROM o ORDER BY b DESC",
            "2,7 | NULL,6 | 3,5 | 1,4 | 1.5,3 | NULL,2 | 2,1",
        ),
        // A term that is equal to the expression of a result column.
        (
            "SELECT a + 1, b FROM o ORDER BY a + 1 DESC, 2",
            "4,5 | 3,1 | 3,7 | 2.5,3 | 2,4 | NULL,2 | NULL,6",
        ),
        ("SELECT b, - b FROM o ORDER BY -b DESC", negated),
        // An alias.
        (
            "SELECT a AS x, b FROM o ORDER BY x, b",
            "NULL,2 | NULL,6 | 1,4 | 1.5,3 | 2,1 | 2,7 | 3,5",
        ),
        (
            "SELECT a AS x, b FROM o WHERE b < 4 ORDER BY X",
            "NULL,2 | 1.5,3 | 2,1",
        ),
        ("SELECT b x FROM o ORDER BY x DESC", descending),
        // A name that is an alias and a column is the alias, also in parentheses. In a larger
        // expression, and with its table, it is the column.
        ("SELECT b AS a FROM o ORDER BY a", table),
        ("SELECT b AS a FROM o ORDER BY a DESC", descending),
        ("SELECT b AS a FROM o ORDER BY (a)", table),
        ("SELECT b AS a FROM o ORDER BY o.a, b", by_a),
        ("SELECT b AS a FROM o ORDER BY a + 0, b", by_a),
        ("SELECT b AS a FROM o ORDER BY + a, b", by_a),
        // Of two result columns with the alias, the first one. A column of a `*` has its
        // name as an alias.
        ("SELECT b AS x, - b AS x FROM o ORDER BY x", negated),
        (
            "SELECT - b AS x, b AS x FROM o ORDER BY x",
            "-7,7 | -6,6 | -5,5 | -4,4 | -3,3 | -2,2 | -1,1",
        ),
        (
            "SELECT *, a AS b FROM o ORDER BY b DESC",
            "2,7,2 | NULL,6,NULL | 3,5,3 | 1,4,1 | 1.5,3,1.5 | NULL,2,NULL | 2,1,2",
        ),
        // An integer literal with a sign or in parentheses is the number of a result column.
        ("SELECT b FROM o ORDER BY +1 DESC", descending),
        ("SELECT b FROM o ORDER BY (1) DESC", descending),
        ("SELECT b FROM o ORDER BY - -1 DESC", descending),
        (
            "SELECT b FROM o ORDER BY - 0",
            "error: ORDER BY term 1 out of range - should be between 1 and 1",
        ),
        (
            "SELECT b FROM o ORDER BY 2147483647",
            "error: ORDER BY term 1 out of range - should be between 1 and 1",
        ),
        // Each other constant sorts no row.
        ("SELECT b FROM o ORDER BY 1 + 0 DESC", table),
        ("SELECT b FROM o ORDER BY 1.0 DESC", table),
        ("SELECT b FROM o ORDER BY NULL DESC", table),
        ("SELECT b FROM o ORDER BY 2147483648", table),
        ("SELECT b FROM o ORDER BY 9223372036854775807", table),
        (
            "SELECT b FROM o ORDER BY nosuch",
            "error: no such column: nosuch",
        ),
    ]);
}

#[test]
fn term_has_asc_or_desc_and_nulls_first_or_nulls_last() {
    on_tables(&[
        (
            "SELECT a, b FROM o ORDER BY 1 NULLS LAST, 2",
            "1,4 | 1.5,3 | 2,1 | 2,7 | 3,5 | NULL,2 | NULL,6",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1 NULLS FIRST, 2",
            "NULL,2 | NULL,6 | 1,4 | 1.5,3 | 2,1 | 2,7 | 3,5",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1 DESC NULLS FIRST, 2",
            "NULL,2 | NULL,6 | 3,5 | 2,1 | 2,7 | 1.5,3 | 1,4",
        ),
        (
            "SELECT a, b FROM o ORDER BY 1 DESC NULLS LAST, 2 DESC",
            "3,5 | 2,7 | 2,1 | 1.5,3 | 1,4 | NULL,6 | NULL,2",
        ),
        (
            "SELECT a, b FROM o ORDER BY a ASC NULLS LAST, b DESC NULLS FIRST",
            "1,4 | 1.5,3 | 2,7 | 2,1 | 3,5 | NULL,6 | NULL,2",
        ),
        (
            "SELECT a, b FROM o ORDER BY a + 0 DESC NULLS FIRST, b",
            "NULL,2 | NULL,6 | 3,5 | 2,1 | 2,7 | 1.5,3 | 1,4",
        ),
        (
            "select a, b from o order by a nulls last, b desc",
            "1,4 | 1.5,3 | 2,7 | 2,1 | 3,5 | NULL,6 | NULL,2",
        ),
        // Errors of the syntax in SQLite too.
        (
            "SELECT a FROM o ORDER BY 1 NULLS",
            "error: unexpected end of the statement",
        ),
        (
            "SELECT a FROM o ORDER BY 1 NULLS LAST DESC",
            "error: unsupported syntax at Word(\"DESC\")",
        ),
        (
            "SELECT a FROM o ORDER BY 1 NULLS FIRST LAST",
            "error: unsupported syntax at Word(\"LAST\")",
        ),
    ]);
}

#[test]
fn each_term_form_works_with_group_by_aggregate_distinct_and_insert() {
    let distinct = "error: an ORDER BY term that is not a result column is not supported in a \
                    SELECT DISTINCT";
    on_tables(&[
        // With `GROUP BY`.
        (
            "SELECT a, COUNT(*) FROM o GROUP BY a ORDER BY a DESC",
            "3,1 | 2,2 | 1.5,1 | 1,1 | NULL,2",
        ),
        (
            "SELECT a, COUNT(*) FROM o GROUP BY a ORDER BY 2 DESC, a",
            "NULL,2 | 2,2 | 1,1 | 1.5,1 | 3,1",
        ),
        (
            "SELECT a, COUNT(*) AS c FROM o GROUP BY a ORDER BY c DESC, a DESC",
            "2,2 | NULL,2 | 3,1 | 1.5,1 | 1,1",
        ),
        (
            "SELECT a FROM o GROUP BY a ORDER BY a + 1 DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT a + 1 FROM o GROUP BY a + 1 ORDER BY a + 1 DESC",
            "4 | 3 | 2.5 | 2 | NULL",
        ),
        (
            "SELECT a FROM o GROUP BY a ORDER BY SUM(b), a",
            "1.5 | 1 | 3 | NULL | 2",
        ),
        // With an aggregate function and no `GROUP BY`.
        ("SELECT COUNT(*), MAX(a) FROM o ORDER BY MAX(a)", "7,3"),
        ("SELECT COUNT(*) FROM o ORDER BY MIN(b), 1", "7"),
        ("SELECT COUNT(*) AS c FROM o ORDER BY c", "7"),
        (
            "SELECT COUNT(*) FROM o ORDER BY 5",
            "error: ORDER BY term 1 out of range - should be between 1 and 1",
        ),
        // An aggregate function in a term of a `SELECT` with none in an item is the error
        // of SQLite.
        (
            "SELECT b FROM o ORDER BY MAX(a)",
            "error: misuse of aggregate: MAX()",
        ),
        (
            "SELECT 1 FROM o ORDER BY COUNT(*)",
            "error: misuse of aggregate: COUNT()",
        ),
        // With `DISTINCT`: a term is a result column.
        (
            "SELECT DISTINCT a FROM o ORDER BY a DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT DISTINCT a AS x FROM o ORDER BY x DESC",
            "3 | 2 | 1.5 | 1 | NULL",
        ),
        (
            "SELECT DISTINCT a + 1 FROM o ORDER BY a + 1 DESC",
            "4 | 3 | 2.5 | 2 | NULL",
        ),
        (
            "SELECT DISTINCT a + 1 FROM o ORDER BY A + 1 DESC",
            "4 | 3 | 2.5 | 2 | NULL",
        ),
        (
            "SELECT DISTINCT a + 1 FROM o ORDER BY o.a + 1 DESC",
            "4 | 3 | 2.5 | 2 | NULL",
        ),
        // SQLite gives `4`, `3`, `2.5`, `2`, `NULL` for the next one, and the rows of the
        // table with no row two times for the one after it.
        ("SELECT DISTINCT a + 1 FROM o ORDER BY 1 + a DESC", distinct),
        ("SELECT DISTINCT a FROM o ORDER BY 1 + 1", distinct),
        // In `INSERT ... SELECT`.
        ("CREATE TABLE c(a INTEGER)", ""),
        ("INSERT INTO c SELECT b FROM o ORDER BY a DESC, b", ""),
        ("SELECT a FROM c", "5 | 1 | 7 | 3 | 4 | 2 | 6"),
    ]);
}

// SQLite 3.46.1 computes no term of a `SELECT` without `FROM` and of an `EXISTS`, and each
// term of a `SELECT` with `FROM` that has a row.
#[test]
fn term_is_computed_for_each_row_of_a_select_with_from() {
    let lowest = "abs(-9223372036854775807 - 1)";
    on_tables(&[
        ("SELECT 1 AS x ORDER BY x", "1"),
        ("SELECT 1 ORDER BY 2 + 3", "1"),
        ("SELECT 1 AS x, 2 AS y ORDER BY y DESC, x", "1,2"),
        ("SELECT 1 ORDER BY COUNT(*)", "1"),
        ("SELECT COUNT(*) ORDER BY MAX(1) DESC", "1"),
        (&format!("SELECT 1 ORDER BY {lowest}"), "1"),
        (
            &format!("SELECT 1 FROM o ORDER BY {lowest}"),
            "error: integer overflow",
        ),
        (
            &format!("SELECT 1 FROM o WHERE b = 1 ORDER BY {lowest}"),
            "error: integer overflow",
        ),
        (&format!("SELECT 1 FROM emp ORDER BY {lowest}"), ""),
        (
            "SELECT EXISTS(SELECT a FROM o ORDER BY abs(b - 9223372036854775807 - 2))",
            "1",
        ),
        // SQLite gives "no such column: nosuch".
        (
            "SELECT 1 ORDER BY nosuch",
            "error: unsupported syntax at Word(\"nosuch\")",
        ),
        // A text value in a term that is no result column. SQLite gives `2`, `1`.
        (
            "SELECT a FROM ot ORDER BY s",
            "error: ORDER BY on a column with a text value is not supported",
        ),
    ]);
}

#[test]
fn result_row_limit_holds_with_an_order_by() {
    let mut tables = check(&TABLES);
    let mut limits = super::super::Limits {
        result_row_limit: Some(6),
        ..Default::default()
    };
    let error = super::super::execute_one(&mut tables, &mut limits, "SELECT a FROM o ORDER BY 1");
    assert_eq!(
        error.unwrap_err().to_string(),
        "the result has more than 6 rows"
    );
    let sql = "SELECT a FROM o WHERE a IS NOT NULL ORDER BY 1";
    let rows = super::super::execute_one(&mut tables, &mut limits, sql).unwrap();
    assert_eq!(rows.len(), 5);
}

// Ticket #205. `Top` holds the rows of the `LIMIT` and no other row, for each number of
// rows that it takes, and two rows that are equal in the term keep their order.
#[test]
fn top_holds_the_first_rows_of_the_sort_and_no_other_row() {
    use super::super::value::Cell;
    let terms = [super::Term {
        column: 0,
        descending: false,
        nulls_first: true,
    }];
    let mut top = super::Top::new(&terms, 3);
    for at in 0..1000i64 {
        // The term has the values 4, 3, 2, 1, 0, 4, 3, ... and the second value is the place.
        let row = vec![Cell::Int(4 - at % 5), Cell::Int(at)];
        top.push(row).unwrap();
        assert!(top.held() <= 3, "{at}");
    }
    let rows: Vec<Vec<i64>> = top
        .into_rows()
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| match cell {
                    Cell::Int(integer) => *integer,
                    _ => -1,
                })
                .collect()
        })
        .collect();
    assert_eq!(rows, [[0, 4], [0, 9], [0, 14]]);
    // A text value in the term is the error of `sort`.
    let mut top = super::Top::new(&terms, 3);
    let error = top.push(vec![Cell::Text("a".into())]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "ORDER BY on a column with a text value is not supported"
    );
}

#[test]
fn insert_takes_the_rows_of_a_select_with_order_by() {
    on_tables(&[
        ("CREATE TABLE c(a INTEGER)", ""),
        (
            "INSERT INTO c SELECT b FROM o WHERE a = 2 ORDER BY 1 DESC",
            "",
        ),
        ("SELECT a FROM c", "7 | 1"),
    ]);
}
