"""The SQL generator of the comparison with SQLite. Python standard library only.

A case is the statements of one new database: first the statements that make and fill the
tables, then the queries. A case has CASE_SIZES[group] statements, and each statement comes with
a flag that is True when the rows of its result are compared in order.
The cases of a group depend only on the group name, the seed and the case number, through
random.Random("<group>:<seed>:<case>"). A text seed gives the same numbers on each machine and
in each Python run, because random does not use the hash of the text. No code here reads a set,
so no order changes from run to run.
compare.py imports this file from the same folder. docs/compare.md has the groups.
"""

import random

GROUPS = ("expr", "select", "aggregate", "order", "subquery", "compound", "write", "schema")
CASE_SIZE = 10
# A case of the group expr has no table, so it has one statement. With more, the first statement
# that lekha cannot run would skip the next ones, and no row of a table could explain a difference.
CASE_SIZES = {group: 1 if group == "expr" else CASE_SIZE for group in GROUPS}

# Literals for expressions. The large integers test the limits of 64 bits.
INTEGERS = ["0", "1", "2", "3", "5", "7", "10", "42", "-1", "-3", "100", "2147483648", "9223372036854775807", "-9223372036854775808"]
REALS = ["0.5", "1.5", "-2.5", "3.25", "0.1", "1.0", "-0.0", "1e3", "2.5e-3", "1e308", "3.14159"]
TEXTS = ["''", "'a'", "'b'", "'B'", "'abc'", "'Abc'", "'abc '", "'x y'", "' a '", "'10'", "'1.5'", "'-3'", "'%'", "'_b'", "'it''s'", "'é'", "'ÄÖ'", "'a*c'", "'[ab]'"]
# Values for tables. A real is an exact binary fraction that is not a whole number. So a sum
# does not depend on the order of the rows, and an integer and a real in a column are never
# equal: two orders of equal values cannot both be right.
TABLE_INTEGERS = ["0", "1", "2", "3", "4", "5", "7", "10", "-1", "-2"]
TABLE_REALS = ["0.5", "1.5", "-2.5", "3.25", "-0.75", "10.125", "2.5"]
TABLE_TEXTS = ["''", "'a'", "'b'", "'B'", "'abc'", "'Abc'", "'abc '", "'10'", "'1.5'", "'é'"]
COLUMN_TYPES = ["INTEGER", "REAL", "TEXT", ""]

# The operators of section 2 of https://www.sqlite.org/lang_expr.html.
UNARY = ["-", "+", "~", "NOT "]
BINARY = ["+", "-", "*", "/", "%", "||", "&", "|", "<<", ">>", "<", "<=", ">", ">=", "=", "==", "<>", "!=",
          "IS", "IS NOT", "IS DISTINCT FROM", "IS NOT DISTINCT FROM", "AND", "OR"]
CAST_TYPES = ["INTEGER", "INT", "REAL", "FLOAT", "TEXT", "VARCHAR(10)", "CLOB", "BLOB", "NUMERIC", "DECIMAL(10,2)", "BOOLEAN"]
COLLATIONS = ["BINARY", "NOCASE", "RTRIM"]
PATTERNS = ["'a%'", "'%b%'", "'_b%'", "'A%'", "'%'", "'a*'", "'*b*'", "'[ab]*'", "'?b*'", "'abc'"]
JSON_TEXTS = ["'[1, 2]'", "'{\"a\": 2}'", "json_object('a', 1)"]
JSON_PATHS = ["'$.a'", "'$[1]'", "0", "'a'"]
FORMATS = ["'%d'", "'%s'", "'%5.2f'", "'%x'", "'%-4s|'", "'%c'", "'%q'", "'%%'", "'%e'", "'%.3g'", "'%i %s'"]
# The scalar functions of https://www.sqlite.org/lang_corefunc.html that give the same result
# each time, with the lowest and the highest number of arguments. The functions that need an
# argument of one form are in function_call.
FUNCTIONS = {
    "abs": (1, 1), "char": (0, 3), "coalesce": (2, 4), "concat": (1, 3), "concat_ws": (2, 4),
    "hex": (1, 1), "ifnull": (2, 2), "iif": (3, 3), "instr": (2, 2), "length": (1, 1),
    "likely": (1, 1), "lower": (1, 1), "ltrim": (1, 2), "max": (2, 3), "min": (2, 3),
    "nullif": (2, 2), "octet_length": (1, 1), "quote": (1, 1), "replace": (3, 3), "round": (1, 2),
    "rtrim": (1, 2), "sign": (1, 1), "substr": (2, 3), "substring": (2, 3), "trim": (1, 2),
    "typeof": (1, 1), "unicode": (1, 1), "unlikely": (1, 1), "upper": (1, 1),
}
FUNCTION_NAMES = list(FUNCTIONS) + ["printf", "format", "glob", "like", "likelihood", "unhex", "zeroblob"]
AGGREGATES = ["count", "sum", "total", "min", "max", "avg"]
JOINS = [", ", " CROSS JOIN ", " JOIN ", " INNER JOIN ", " LEFT JOIN ", " NATURAL JOIN ", " NATURAL LEFT JOIN "]
COMPOUND = [" UNION ", " UNION ALL ", " EXCEPT ", " INTERSECT "]
CONFLICTS = ["ROLLBACK", "ABORT", "FAIL", "IGNORE", "REPLACE"]


def case(group, seed, number):
    """The statements of one case: a list of (sql, ordered)."""
    rng = random.Random(f"{group}:{seed}:{number}")
    makers = {
        "expr": expr_case,
        "select": select_case,
        "aggregate": aggregate_case,
        "order": order_case,
        "subquery": subquery_case,
        "compound": compound_case,
        "write": write_case,
        "schema": schema_case,
    }
    return makers[group](rng)


def literal(rng):
    roll = rng.random()
    if roll < 0.45:
        return rng.choice(INTEGERS)
    if roll < 0.6:
        return "NULL"
    if roll < 0.75:
        return rng.choice(REALS)
    if roll < 0.95:
        return rng.choice(TEXTS)
    return rng.choice(["x'41'", "x''", "TRUE", "FALSE"])


def operand(rng, columns, depth):
    """An expression for an operator. Half of them have parentheses, so the rest test the precedence."""
    text = expr(rng, columns, depth)
    if rng.random() < 0.5:
        return f"({text})"
    return text


def expr(rng, columns, depth):
    """A random expression. columns are the names of the columns that it can read."""
    if depth <= 0 or rng.random() < 0.25:
        if columns and rng.random() < 0.6:
            return rng.choice(columns)
        return literal(rng)
    depth -= 1
    roll = rng.random()
    if roll < 0.35:
        return f"{operand(rng, columns, depth)} {rng.choice(BINARY)} {operand(rng, columns, depth)}"
    if roll < 0.43:
        text = operand(rng, columns, depth)
        # A space keeps "- -1" from being "--1", which starts a comment.
        if text.startswith("-"):
            text = " " + text
        return rng.choice(UNARY) + text
    if roll < 0.58:
        return function_call(rng, columns, depth)
    if roll < 0.65:
        return case_expr(rng, columns, depth)
    if roll < 0.71:
        return f"CAST({expr(rng, columns, depth)} AS {rng.choice(CAST_TYPES)})"
    if roll < 0.77:
        low, high = operand(rng, columns, depth), operand(rng, columns, depth)
        return f"{operand(rng, columns, depth)} {rng.choice(['', 'NOT '])}BETWEEN {low} AND {high}"
    if roll < 0.83:
        items = ", ".join(expr(rng, columns, depth) for _ in range(rng.randint(0, 4)))
        return f"{operand(rng, columns, depth)} {rng.choice(['', 'NOT '])}IN ({items})"
    if roll < 0.89:
        left = operand(rng, columns, depth)
        word = rng.choice(["LIKE", "NOT LIKE", "GLOB", "NOT GLOB"])
        if rng.random() < 0.3:
            return f"{left} {word} {operand(rng, columns, depth)}"
        escape = " ESCAPE '\\'" if word.endswith("LIKE") and rng.random() < 0.15 else ""
        return f"{left} {word} {rng.choice(PATTERNS)}{escape}"
    if roll < 0.93:
        return operand(rng, columns, depth) + rng.choice([" IS NULL", " IS NOT NULL", " ISNULL", " NOTNULL", " NOT NULL"])
    if roll < 0.98:
        return f"{operand(rng, columns, depth)} COLLATE {rng.choice(COLLATIONS)} = {operand(rng, columns, depth)}"
    # Rare operators: -> and ->> need JSON. MATCH and REGEXP have no function in SQLite, so SQLite rejects them.
    word = rng.choice(["->", "->>", "MATCH", "REGEXP"])
    if word in ("->", "->>"):
        return f"{rng.choice(JSON_TEXTS)} {word} {rng.choice(JSON_PATHS)}"
    return f"{operand(rng, columns, depth)} {word} {operand(rng, columns, depth)}"


def case_expr(rng, columns, depth):
    base = ""
    if rng.random() < 0.4:
        base = " " + expr(rng, columns, depth)
    branches = ""
    for _ in range(rng.randint(1, 3)):
        branches += f" WHEN {expr(rng, columns, depth)} THEN {expr(rng, columns, depth)}"
    otherwise = ""
    if rng.random() < 0.6:
        otherwise = f" ELSE {expr(rng, columns, depth)}"
    return f"CASE{base}{branches}{otherwise} END"


def function_call(rng, columns, depth):
    name = rng.choice(FUNCTION_NAMES)
    if name in ("printf", "format"):
        args = [rng.choice(FORMATS)] + [expr(rng, columns, depth) for _ in range(rng.randint(0, 2))]
    elif name in ("glob", "like"):
        args = [rng.choice(PATTERNS), expr(rng, columns, depth)]
    elif name == "likelihood":
        args = [expr(rng, columns, depth), rng.choice(["0.5", "0.0625", "1.0"])]
    elif name == "unhex":
        args = [rng.choice(["'4142'", "'41 42'", "'zz'", "''", "'c3a9'"])]
    elif name == "zeroblob":
        args = [rng.choice(["0", "1", "3"])]
    else:
        low, high = FUNCTIONS[name]
        args = [expr(rng, columns, depth) for _ in range(rng.randint(low, high))]
    return f"{name}({', '.join(args)})"


def table_value(rng, column_type):
    """A literal for a column of this type. A column has a value of another type in some rows."""
    if rng.random() < 0.15:
        return "NULL"
    # A REAL column has only reals that are not whole numbers: an integer there becomes a whole real.
    if column_type == "" or (column_type != "REAL" and rng.random() < 0.1):
        column_type = rng.choice(["INTEGER", "REAL", "TEXT"])
    if column_type == "INTEGER":
        return rng.choice(TABLE_INTEGERS)
    if column_type == "REAL":
        return rng.choice(TABLE_REALS)
    return rng.choice(TABLE_TEXTS)


def make_tables(rng, count):
    """The statements that make and fill count tables t1, t2, ..., and the column names of each table.
    Half of the cases have only INTEGER columns with integers and NULL, so the engine of today can make them."""
    integer_only = rng.random() < 0.5
    statements = []
    tables = {}
    for number in range(1, count + 1):
        name = f"t{number}"
        names = rng.sample(["a", "b", "c", "d"], rng.randint(2, 3))
        types = []
        for _ in names:
            types.append("INTEGER" if integer_only else rng.choice(COLUMN_TYPES))
        definitions = ", ".join(f"{column} {kind}".strip() for column, kind in zip(names, types))
        statements.append((f"CREATE TABLE {name} ({definitions})", False))
        rows = []
        for _ in range(rng.randint(0, 20)):
            if integer_only:
                values = [rng.choice(TABLE_INTEGERS + ["NULL"]) for _ in types]
            else:
                values = [table_value(rng, kind) for kind in types]
            rows.append("(" + ", ".join(values) + ")")
        if rows:
            statements.append((f"INSERT INTO {name} VALUES {', '.join(rows)}", False))
        tables[name] = names
    return statements, tables


def from_clause(rng, tables, most):
    """A FROM clause over one to `most` of the tables, and the qualified names of its columns."""
    names = rng.sample(list(tables), rng.randint(1, min(most, len(tables))))
    text = ""
    columns = []
    for index, name in enumerate(names):
        ref = name
        entry = name
        if rng.random() < 0.3:
            ref = f"x{index}"
            entry = f"{name} AS {ref}"
        mine = [f"{ref}.{column}" for column in tables[name]]
        if index == 0:
            text = entry
        else:
            join = rng.choice(JOINS)
            text += join + entry
            if join in (" JOIN ", " INNER JOIN ", " LEFT JOIN "):
                earlier = [column.split(".")[1] for column in columns]
                common = [column for column in tables[name] if column in earlier]
                if common and rng.random() < 0.3:
                    text += f" USING ({rng.choice(common)})"
                elif rng.random() < 0.8:
                    text += f" ON {rng.choice(mine)} = {rng.choice(columns)}"
                else:
                    text += f" ON {expr(rng, columns + mine, 1)}"
        columns += mine
    return text, columns


def expr_case(rng):
    items = ", ".join(expr(rng, [], 3) for _ in range(rng.randint(1, 3)))
    return [(f"SELECT {items}", False)]


def select_case(rng):
    statements, tables = make_tables(rng, rng.randint(1, 3))
    while len(statements) < CASE_SIZE:
        source, columns = from_clause(rng, tables, 3)
        roll = rng.random()
        if roll < 0.1:
            items = "*"
        elif roll < 0.15:
            items = rng.choice(columns).split(".")[0] + ".*"
        else:
            items = ", ".join(expr(rng, columns, 1) for _ in range(rng.randint(1, 3)))
        distinct = "DISTINCT " if rng.random() < 0.2 else ""
        where = f" WHERE {expr(rng, columns, 2)}" if rng.random() < 0.6 else ""
        statements.append((f"SELECT {distinct}{items} FROM {source}{where}", False))
    return statements


def aggregate_call(rng, columns):
    if rng.random() < 0.1:
        return "count(*)"
    column = rng.choice(columns)
    name = rng.choice(AGGREGATES + ["group_concat"])
    distinct = "DISTINCT " if rng.random() < 0.2 else ""
    if name == "group_concat":
        # The ORDER BY is the column itself, so the text has one right order.
        # A DISTINCT aggregate takes one argument, so it has no separator.
        separator = "" if distinct else rng.choice(["", ", ','", ", '-'"])
        return f"group_concat({distinct}{column}{separator} ORDER BY {column})"
    argument = column
    # min and max read a column only: of two equal values of two types, either one could be the answer.
    # sum, total and avg add in the order of the rows. A large literal could overflow in one order and
    # not in the other, and a division gives a real that rounds. So they get only small values and no division.
    if name == "count" and rng.random() < 0.3:
        argument = expr(rng, columns, 1)
    elif name in ("sum", "total", "avg") and rng.random() < 0.3:
        other = rng.choice(columns + TABLE_INTEGERS + TABLE_REALS)
        argument = f"{column} {rng.choice(['+', '-', '*'])} {other}"
    return f"{name}({distinct}{argument})"


def aggregate_case(rng):
    statements, tables = make_tables(rng, rng.randint(1, 2))
    while len(statements) < CASE_SIZE:
        source, columns = from_clause(rng, tables, 2)
        keys = rng.sample(columns, rng.randint(0, 2))
        items = keys + [aggregate_call(rng, columns) for _ in range(rng.randint(1, 3))]
        sql = f"SELECT {', '.join(items)} FROM {source}"
        if rng.random() < 0.4:
            sql += f" WHERE {expr(rng, columns, 1)}"
        if keys:
            sql += " GROUP BY " + ", ".join(keys)
            if rng.random() < 0.4:
                operator = rng.choice([">", "<", "=", ">=", "<>"])
                sql += f" HAVING {aggregate_call(rng, columns)} {operator} {rng.choice(TABLE_INTEGERS)}"
        statements.append((sql, False))
    return statements


def order_case(rng):
    statements, tables = make_tables(rng, rng.randint(1, 2))
    while len(statements) < CASE_SIZE:
        source, columns = from_clause(rng, tables, 2)
        picked = rng.sample(columns, rng.randint(1, min(3, len(columns))))
        items = []
        names = []
        for index, column in enumerate(picked):
            # Each form keeps the type of the value or makes text, so it never makes a whole real next to an
            # equal integer. The minus sign would: -'abc' is the integer 0 and -0.0 is a real.
            text = rng.choice(["{}", "+{}", "lower({})", "upper({})", "{} || 'z'"]).format(column)
            name = text
            if rng.random() < 0.3:
                name = f"o{index}"
                text += f" AS {name}"
            items.append(text)
            names.append(name)
        # The ORDER BY names each result column, in a random order, or only some of them.
        terms = []
        ordered = True
        for index in rng.sample(range(len(items)), len(items)):
            if rng.random() < 0.15:
                ordered = False
                continue
            if rng.random() < 0.4:
                term = str(index + 1)
            else:
                term = names[index]
                collation = rng.choice(["", "", "", "BINARY", "NOCASE", "RTRIM"])
                if collation:
                    term += f" COLLATE {collation}"
                if collation in ("NOCASE", "RTRIM"):
                    ordered = False
            term += rng.choice(["", " ASC", " DESC"]) + rng.choice(["", "", " NULLS FIRST", " NULLS LAST"])
            terms.append(term)
        if rng.random() < 0.2:
            terms.insert(rng.randint(0, len(terms)), rng.choice(columns) + rng.choice(["", " DESC"]))
        sql = f"SELECT {', '.join(items)} FROM {source}"
        if rng.random() < 0.3:
            sql += f" WHERE {expr(rng, columns, 1)}"
        if not terms:
            ordered = False
        else:
            sql += " ORDER BY " + ", ".join(terms)
        # A LIMIT on rows that have two right orders could keep other rows, so it needs the full order.
        if ordered and rng.random() < 0.5:
            sql += f" LIMIT {rng.choice(['0', '1', '3', '5', '-1'])}"
            if rng.random() < 0.5:
                sql += f" OFFSET {rng.choice(['0', '1', '2', '4'])}"
        statements.append((sql, ordered))
    return statements


def subquery_case(rng):
    statements, tables = make_tables(rng, 2)
    outer = [f"t1.{column}" for column in tables["t1"]]
    inner = [f"t2.{column}" for column in tables["t2"]]
    while len(statements) < CASE_SIZE:
        items = ", ".join(expr(rng, outer, 1) for _ in range(rng.randint(1, 2)))
        roll = rng.random()
        if roll < 0.2:
            where = f" WHERE {expr(rng, inner, 1)}" if rng.random() < 0.5 else ""
            word = rng.choice(["IN", "NOT IN"])
            sql = f"SELECT {items} FROM t1 WHERE {rng.choice(outer)} {word} (SELECT {rng.choice(inner)} FROM t2{where})"
        elif roll < 0.35:
            word = rng.choice(["EXISTS", "NOT EXISTS"])
            operator = rng.choice(["=", "<", ">", "<>"])
            sql = f"SELECT {items} FROM t1 WHERE {word} (SELECT 1 FROM t2 WHERE {rng.choice(inner)} {operator} {rng.choice(outer)})"
        elif roll < 0.55:
            # A scalar subquery with more than one row gives its first row, so it has an aggregate or a full order.
            if rng.random() < 0.6:
                value = f"{rng.choice(['max', 'min', 'count', 'sum'])}({rng.choice(inner)})"
                tail = f" WHERE {rng.choice(inner)} = {rng.choice(outer)}" if rng.random() < 0.6 else ""
            else:
                value = rng.choice(inner)
                tail = f" ORDER BY 1{rng.choice(['', ' DESC'])} LIMIT 1"
            sql = f"SELECT {items}, (SELECT {value} FROM t2{tail}) FROM t1"
        elif roll < 0.7:
            picked = rng.sample(tables["t1"], rng.randint(1, len(tables["t1"])))
            where = f" WHERE {expr(rng, picked, 1)}" if rng.random() < 0.5 else ""
            sql = f"SELECT {', '.join('s.' + c for c in picked)} FROM (SELECT {', '.join(picked)} FROM t1{where}) AS s"
            if rng.random() < 0.5:
                sql += f" WHERE s.{rng.choice(picked)} IN (SELECT {rng.choice(tables['t2'])} FROM t2)"
        elif roll < 0.85:
            column = rng.choice(tables["t2"])
            where = f" WHERE {expr(rng, [column], 1)}" if rng.random() < 0.5 else ""
            sql = f"WITH c AS (SELECT {column} AS v FROM t2{where}) "
            if rng.random() < 0.5:
                sql += "SELECT v, count(*) FROM c GROUP BY v"
            else:
                sql += f"SELECT {items}, c.v FROM t1 JOIN c ON c.v = {rng.choice(outer)}"
        else:
            # The recursion stops at 20 rows at most, so it always ends.
            start, stop = rng.randint(-2, 3), rng.randint(0, 20)
            sql = f"WITH RECURSIVE r(n) AS (SELECT {start} UNION ALL SELECT n + 1 FROM r WHERE n < {stop}) "
            if rng.random() < 0.5:
                sql += f"SELECT n FROM r WHERE n IN (SELECT {rng.choice(outer)} FROM t1)"
            else:
                sql += f"SELECT n, {expr(rng, ['n'], 1)} FROM r"
        statements.append((sql, False))
    return statements


def compound_part(rng, tables, width):
    if rng.random() < 0.2:
        rows = []
        for _ in range(rng.randint(1, 3)):
            rows.append("(" + ", ".join(table_value(rng, "") for _ in range(width)) + ")")
        return "VALUES " + ", ".join(rows)
    name = rng.choice(list(tables))
    columns = rng.sample(tables[name], width)
    where = f" WHERE {expr(rng, columns, 1)}" if rng.random() < 0.4 else ""
    return f"SELECT {', '.join(columns)} FROM {name}{where}"


def compound_case(rng):
    statements, tables = make_tables(rng, 2)
    while len(statements) < CASE_SIZE:
        width = rng.randint(1, 2)
        part = compound_part(rng, tables, width)
        sql = part
        for _ in range(rng.randint(0, 2)):
            # One part in 20 has another width, which SQLite rejects.
            part_width = width if rng.random() < 0.95 else 3 - width
            part = compound_part(rng, tables, part_width)
            sql += rng.choice(COMPOUND) + part
        ordered = False
        # SQLite rejects an ORDER BY after VALUES.
        if not part.startswith("VALUES") and rng.random() < 0.4:
            # An ORDER BY with each column number gives one right order.
            numbers = rng.sample(range(1, width + 1), width)
            sql += " ORDER BY " + ", ".join(f"{n}{rng.choice(['', ' DESC'])}" for n in numbers)
            ordered = True
            if rng.random() < 0.4:
                sql += f" LIMIT {rng.randint(0, 4)}"
        statements.append((sql, ordered))
    return statements


# The group write makes tables with what lekha supports, from the sections "CREATE TABLE", "DEFAULT" and
# "CREATE INDEX" of README.md: INTEGER columns, one INTEGER PRIMARY KEY, DEFAULT and a unique index.
# Its values are small integers and NULL, so no value is a text and no arithmetic overflows.
WRITE_LITERALS = ["0", "1", "2", "3", "5", "7", "-1", "-2", "NULL"]
WRITE_DEFAULTS = ["", "", " DEFAULT 0", " DEFAULT 7", " DEFAULT -1", " DEFAULT NULL"]
WRITE_BINARY = ["+", "-", "*", "/", "%", "=", "<>", "<", "<=", ">", ">=", "AND", "OR"]
WRITE_UPDATE_CONFLICTS = ["", "", "OR ROLLBACK ", "OR ABORT ", "OR IGNORE ", "OR REPLACE "]
WRITE_T2 = ["t2.id", "t2.a", "t2.b"]
WRITE_SELECT = "SELECT * FROM t1"


def write_expr(rng, columns, depth):
    """An expression of the group write, with the operators and functions of the section "Expressions" of README.md.
    Each operand that is not a name or a literal has parentheses. The right operand of * is a literal, so a
    value grows slowly over the writes of a case and never overflows."""
    if depth <= 0 or rng.random() < 0.3:
        if columns and rng.random() < 0.6:
            return rng.choice(columns)
        return rng.choice(WRITE_LITERALS)
    depth -= 1

    def part():
        return f"({write_expr(rng, columns, depth)})"

    roll = rng.random()
    if roll < 0.4:
        operator = rng.choice(WRITE_BINARY)
        left = part()
        right = rng.choice(WRITE_LITERALS) if operator == "*" else part()
        return f"{left} {operator} {right}"
    if roll < 0.5:
        return rng.choice(["-", "NOT "]) + part()
    if roll < 0.6:
        return part() + rng.choice([" IS NULL", " IS NOT NULL"])
    if roll < 0.7:
        test, low, high = part(), part(), part()
        return f"{test} {rng.choice(['', 'NOT '])}BETWEEN {low} AND {high}"
    if roll < 0.8:
        test = part()
        items = ", ".join(rng.choice(WRITE_LITERALS) for _ in range(rng.randint(1, 3)))
        return f"{test} {rng.choice(['', 'NOT '])}IN ({items})"
    if roll < 0.9:
        condition, result = part(), part()
        otherwise = f" ELSE {part()}" if rng.random() < 0.6 else ""
        return f"CASE WHEN {condition} THEN {result}{otherwise} END"
    name = rng.choice(["abs", "coalesce", "nullif"])
    count = {"abs": 1, "coalesce": rng.randint(2, 3), "nullif": 2}[name]
    return f"{name}({', '.join(write_expr(rng, columns, depth) for _ in range(count))})"


def write_statement(rng, columns, updated, first):
    """One write to t1 of the group write. The first write of a case is an INSERT, so later writes find rows.
    columns are the columns of t1, and updated the ones that an UPDATE can set."""
    key = "id" in columns
    names = columns + ["t1." + c for c in columns]
    qualified = ["t1." + c for c in columns]

    def head():
        if rng.random() < 0.15:
            return "REPLACE INTO t1"
        return "INSERT " + rng.choice(["", "", "OR " + rng.choice(CONFLICTS) + " "]) + "INTO t1"

    def column_list():
        # lekha needs the INTEGER PRIMARY KEY in the list (section "INSERT" of README.md), so it is always there.
        picked = rng.sample([c for c in columns if c != "id"], rng.randint(1, 3))
        if key:
            picked.insert(rng.randint(0, len(picked)), "id")
        return picked

    def value(column):
        # The key takes few values, so an INSERT has conflicts.
        if column == "id":
            return str(rng.randint(1, 8))
        return rng.choice(WRITE_LITERALS)

    roll = rng.random() * (0.5 if first else 1.0)
    if roll < 0.25:
        picked = column_list()
        rows = ["(" + ", ".join(value(c) for c in picked) + ")" for _ in range(rng.randint(1, 3))]
        return f"{head()} ({', '.join(picked)}) VALUES {', '.join(rows)}"
    if roll < 0.32:
        return f"{head()} VALUES ({', '.join(value(c) for c in columns)})"
    if roll < 0.37:
        if key:
            return f"{head()} (id) VALUES ({value('id')})"
        return "INSERT INTO t1 DEFAULT VALUES"
    if roll < 0.5:
        picked = column_list()
        items = []
        for column in picked:
            if column == "id":
                items.append(rng.choice(["t2.id", "t2.id + 2", "t2.id + 4"]))
            else:
                items.append(rng.choice(["t2.a", "t2.b", "t2.a + t2.b", rng.choice(WRITE_LITERALS)]))
        sql = f"{head()} ({', '.join(picked)}) SELECT {', '.join(items)} FROM t2"
        if rng.random() < 0.5:
            sql += f" WHERE {write_expr(rng, WRITE_T2, 1)}"
        # The order of the rows decides which row clashes with which, so it must be the one right order: t2.id is unique.
        return sql + " ORDER BY t2.id"
    if roll < 0.72:
        # SQLite checks a unique column after each row of an UPDATE, and OR FAIL keeps the rows before the
        # failed one. Both depend on the order of the rows, so an UPDATE sets no unique column and has no OR FAIL.
        targets = rng.sample(updated, rng.randint(1, min(2, len(updated))))
        assignments = ", ".join(f"{c} = {write_expr(rng, names, 2)}" for c in targets)
        sql = f"UPDATE {rng.choice(WRITE_UPDATE_CONFLICTS)}t1 SET {assignments}"
        if rng.random() < 0.7:
            sql += f" WHERE {write_expr(rng, names, 2)}"
        return sql
    if roll < 0.82:
        # t2.id is unique, so each row of t1 matches one row of t2 at most and the update has one right result.
        # The parentheses keep an OR of the extra condition inside the AND.
        target = rng.choice(updated)
        source = rng.choice(["t2.a", "t2.b", f"t2.a + t1.{target}", f"coalesce(t2.b, t1.{target})"])
        sql = f"UPDATE t1 SET {target} = {source} FROM t2 WHERE t1.{rng.choice(columns)} = t2.id"
        if rng.random() < 0.4:
            sql += f" AND ({write_expr(rng, qualified + WRITE_T2, 1)})"
        return sql
    sql = "DELETE FROM t1"
    if rng.random() < 0.8:
        sql += f" WHERE {write_expr(rng, names, 2)}"
    return sql


def write_case(rng):
    # t1 has the key, the defaults and the unique index. t2 is plain, for INSERT ... SELECT and UPDATE ... FROM.
    columns = ["a", "b", "c"]
    definitions = [f"{column} INTEGER{rng.choice(WRITE_DEFAULTS)}" for column in columns]
    if rng.random() < 0.6:
        definitions.insert(0, "id INTEGER PRIMARY KEY")
        columns.insert(0, "id")
    statements = [(f"CREATE TABLE t1 ({', '.join(definitions)})", False)]
    # The column a is in no unique index, so an UPDATE has a column to set.
    unique = []
    if rng.random() < 0.5:
        unique = rng.choice([["b"], ["c"], ["b", "c"]])
        statements.append((f"CREATE UNIQUE INDEX u1 ON t1 ({', '.join(unique)})", False))
    t2_rows = []
    for number in range(1, rng.randint(1, 6) + 1):
        t2_rows.append(f"({number}, {rng.choice(WRITE_LITERALS)}, {rng.choice(WRITE_LITERALS)})")
    statements.append(("CREATE TABLE t2 (id INTEGER PRIMARY KEY, a INTEGER, b INTEGER)", False))
    statements.append((f"INSERT INTO t2 VALUES {', '.join(t2_rows)}", False))
    updated = [c for c in columns if c != "id" and c not in unique]
    # Each write is followed by a SELECT of the whole table t1, and so is each ROLLBACK that has room for it.
    # BEGIN, COMMIT and ROLLBACK come in their order. An INSERT OR ROLLBACK can end a transaction, and then a
    # COMMIT is an error on both sides.
    in_transaction = False
    first = True
    while len(statements) < CASE_SIZE:
        room = CASE_SIZE - len(statements)
        if room == 1 or (not first and rng.random() < 0.25):
            word = rng.choice(["COMMIT", "ROLLBACK"]) if in_transaction else "BEGIN"
            in_transaction = not in_transaction
            statements.append((word, False))
            if word == "ROLLBACK" and room > 1:
                statements.append((WRITE_SELECT, False))
            continue
        statements.append((write_statement(rng, columns, updated, first), False))
        statements.append((WRITE_SELECT, False))
        first = False
    return statements


def schema_statement(rng, tables, views, number):
    """One schema statement. It changes tables and views as SQLite will when the statement runs."""
    name = rng.choice(list(tables))
    columns = tables[name]
    others = [t for t in tables if t != name] or [name]
    roll = rng.random()
    if roll < 0.2:
        unique = rng.choice(["", "UNIQUE "])
        exists = rng.choice(["", "IF NOT EXISTS "])
        keys = ", ".join(c + rng.choice(["", " DESC"]) for c in rng.sample(columns, rng.randint(1, len(columns))))
        where = f" WHERE {rng.choice(columns)} > 0" if rng.random() < 0.3 else ""
        return f"CREATE {unique}INDEX {exists}i{number} ON {name} ({keys}){where}"
    if roll < 0.4:
        picked = rng.sample(columns, rng.randint(1, len(columns)))
        view = f"v{number}"
        where = f" WHERE {expr(rng, picked, 1)}" if rng.random() < 0.5 else ""
        views[view] = picked
        return f"CREATE VIEW {view} AS SELECT {', '.join(picked)} FROM {name}{where}"
    if roll < 0.55:
        other = rng.choice(others)
        event = rng.choice(["INSERT", "UPDATE", "DELETE"])
        row = "OLD" if event == "DELETE" else "NEW"
        return (f"CREATE TRIGGER g{number} {rng.choice(['AFTER', 'BEFORE'])} {event} ON {name} BEGIN "
                f"INSERT INTO {other} ({rng.choice(tables[other])}) VALUES ({row}.{rng.choice(columns)}); END")
    if roll < 0.65:
        kind = rng.choice(["TABLE", "VIEW", "INDEX", "TRIGGER"])
        exists = rng.choice(["", "IF EXISTS "])
        if kind == "TABLE" and len(tables) > 1:
            del tables[name]
            return f"DROP TABLE {exists}{name}"
        if kind == "VIEW" and views:
            view = rng.choice(list(views))
            del views[view]
            return f"DROP VIEW {exists}{view}"
        prefix = {"TABLE": "t", "VIEW": "v", "INDEX": "i", "TRIGGER": "g"}[kind]
        return f"DROP {kind} {exists}{prefix}{rng.randint(1, number)}"
    if roll < 0.75:
        renamed = f"t{number + 10}"
        tables[renamed] = tables.pop(name)
        return f"ALTER TABLE {name} RENAME TO {renamed}"
    if roll < 0.85:
        old = rng.choice(columns)
        new = f"e{number}"
        columns[columns.index(old)] = new
        return f"ALTER TABLE {name} RENAME COLUMN {old} TO {new}"
    if roll < 0.93 or len(columns) == 1:
        new = f"f{number}"
        columns.append(new)
        return f"ALTER TABLE {name} ADD COLUMN {new} {rng.choice(['INTEGER', 'TEXT', ''])}{rng.choice(['', ' DEFAULT 5'])}"
    old = rng.choice(columns)
    columns.remove(old)
    return f"ALTER TABLE {name} DROP COLUMN {old}"


def schema_case(rng):
    statements, tables = make_tables(rng, 2)
    views = {}
    for number in range(1, rng.randint(2, 4) + 1):
        statements.append((schema_statement(rng, tables, views, number), False))
    if rng.random() < 0.5:
        name = rng.choice(list(tables))
        values = ", ".join(table_value(rng, "") for _ in tables[name])
        statements.append((f"INSERT INTO {name} VALUES ({values})", False))
    relations = {**tables, **views}
    while len(statements) < CASE_SIZE:
        name = rng.choice(list(relations))
        columns = relations[name]
        if rng.random() < 0.3:
            sql = f"SELECT * FROM {name}"
        else:
            sql = f"SELECT {', '.join(rng.sample(columns, rng.randint(1, len(columns))))} FROM {name}"
        if rng.random() < 0.4:
            sql += f" WHERE {expr(rng, columns, 1)}"
        statements.append((sql, False))
    return statements
