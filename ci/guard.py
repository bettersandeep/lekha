#!/usr/bin/env python3
"""The checks of ci/guard.sh that need more than sh: the counts, and the test code against the ticket.

    python3 -I guard.py <base ref>

It runs in a pull request only, from the root of the checkout, and prints one line `guard: ...` for each problem.
Exit code 0: no problem. 1: a problem. Standard library only, Python 3.8 or newer.

Where this code comes from at run time (rule 6 of AGENTS.md): ci/guard.sh writes this file from the base branch
with `git show <base ref>:ci/guard.py` to a folder outside the checkout, and runs it with `python3 -I`. So the
file of the pull request never runs, and no module of the checkout is imported. yantra/runner.py imports this file
from the checkout of the runner, not from the clone of a run.

Inputs of the check of the test code, read only when the pull request changes test code:
- GITHUB_EVENT_PATH: the JSON of the event. `pull_request.body` is the body of the pull request.
- GUARD_TICKET_FILE: a JSON file `{"number": <n>, "body": <text>}` with the ticket. The runner writes it.
  Without it the guard reads the issue with `gh api repos/$GITHUB_REPOSITORY/issues/<n>`, with GH_TOKEN. That issue
  counts only when its author_association is OWNER, MEMBER or COLLABORATOR.
- GUARD_SKIP_TICKET=1: read no ticket, and list the changes. Only the fast signal of ci.yml sets it.
"""
import ast
import json
import os
import re
import subprocess
import sys
import warnings

# The count files. Each column has a rule: "lower" fails when the head is lower than the base, "higher" when it is higher.
# The first field of a line is its key: a file of the suite, or a group of the comparison.
COUNT_FILES = (
    ("tests/slt/baseline.txt", (("passed", "lower"),)),
    ("tests/slt/fullsuite.txt", (("passed", "lower"),)),
    ("tests/compare/baseline.txt", (("agree", "lower"), ("wrong", "higher"))),
)
MAY_CHANGE = "Tests that may change:"
# The rest of that line: names in backticks, with commas between them, and an optional full stop at the end.
NAME_LIST = re.compile(r"\s*`[^`\s]+`(?:\s*,\s*`[^`\s]+`)*\s*\.?\s*")
# The ticket of `Closes #<n>` counts only when its author has access to the repo (the field author_association of GitHub).
TRUSTED_AUTHORS = ("OWNER", "MEMBER", "COLLABORATOR")
# GUARD_SKIP_TICKET=1: the guard reads no ticket. Only the fast signal of ci.yml sets it, because that job runs the
# guard.sh of the pull request and gets no token. guard.yml and the runner never set it.
SKIP_TICKET = "GUARD_SKIP_TICKET"
CLOSES = re.compile(r"(?<!\w)closes\s+#(\d+)\b", re.IGNORECASE)
FENCE = re.compile(r"(`{3,}|~{3,})(.*)")


# ---- The counts. ----


def parse_counts(path, text, columns):
    """Return key -> (line number, numbers) of one count file. ValueError for a line that is not `<key> <n>...`."""
    counts = {}
    for number, line in enumerate(text.splitlines(), 1):
        if not line.strip():
            continue
        fields = line.split()
        if len(fields) != 1 + len(columns) or not all(field.isdigit() for field in fields[1:]):
            wanted = " ".join(["<key>"] + ["<%s>" % name for name, _ in columns])
            raise ValueError("%s, line %d: the line is not `%s`: %r" % (path, number, wanted, line))
        if fields[0] in counts:
            raise ValueError("%s, line %d: the key %s is there two times" % (path, number, fields[0]))
        counts[fields[0]] = (number, tuple(int(field) for field in fields[1:]))
    return counts


def check_counts(path, columns, base, head):
    """The problems of one count file. base, head: its text on the base branch and in the head, or None when it is not there.

    A count of `passed` or `agree` that is lower, a count of `wrong` that is higher, and a key of the base that the
    head does not have each give one line, with the file, the line and both numbers.
    """
    if base is None:
        return []  # the base has no such file: there is nothing to go down from
    if head is None:
        return ["guard: %s is on the base branch and missing in the head" % path]
    try:
        old = parse_counts(path, base, columns)
    except ValueError as error:
        return ["guard: the base branch: %s" % error]
    try:
        new = parse_counts(path, head, columns)
    except ValueError as error:
        return ["guard: the head: %s" % error]
    problems = []
    for key, (old_line, old_numbers) in old.items():
        if key not in new:
            problems.append("guard: %s: the line `%s` (line %d of the base branch) is missing in the head" % (path, key, old_line))
            continue
        line, numbers = new[key]
        for (name, rule), was, now in zip(columns, old_numbers, numbers):
            if (rule == "lower" and now < was) or (rule == "higher" and now > was):
                problems.append(
                    "guard: %s, line %d `%s`: %s is %d in the head and %d on the base branch. It must not be %s."
                    % (path, line, key, name, now, was, rule)
                )
    return problems


# ---- The ticket and the body of the pull request. ----


def outside_fences(text):
    """The lines of a Markdown text that are not in a fenced code block.

    A fence closes only with a fence of the same character, at least as long, with no text after it. So a report
    in a fence of four backticks keeps its own fences of three inside.
    """
    lines, fence = [], None
    for line in (text or "").splitlines():
        found = FENCE.fullmatch(line.strip())
        if fence is None:
            if found and not (found.group(1)[0] == "`" and "`" in found.group(2)):
                fence = found.group(1)
            else:
                lines.append(line)
        elif found and found.group(1)[0] == fence[0] and len(found.group(1)) >= len(fence) and not found.group(2).strip():
            fence = None
    return lines


def may_change(body):
    """Return (names, errors) of the line `Tests that may change:` of a ticket. A ticket with no such line gives ([], [])."""
    lines = [line for line in outside_fences(body) if line.startswith(MAY_CHANGE)]
    if not lines:
        return [], []
    if len(lines) > 1:
        return [], ["the body has more than one line that starts with `%s`" % MAY_CHANGE]
    rest = lines[0][len(MAY_CHANGE) :]
    if not NAME_LIST.fullmatch(rest):
        return [], [
            "the line `%s` is not a list of test names, each in backticks, with commas between them: %r" % (MAY_CHANGE, lines[0])
        ]
    return re.findall(r"`([^`]+)`", rest), []


def closes(body):
    """The numbers of each `Closes #<n>` in the body, outside code blocks and outside inline code."""
    found = set()
    for line in outside_fences(body):
        line = re.sub(r"(`+).*?\1", "", line)
        found.update(int(number) for number in CLOSES.findall(line))
    return sorted(found)


# ---- Test code. ----

SEPARATOR = {"python": ".", "rust": "::"}
COMMENT = {"python": "#", "rust": "//"}


def language(path):
    name = path.rsplit("/", 1)[-1]
    if name.endswith(".py") and name.startswith("test_"):
        return "python"
    if name.endswith(".rs"):
        return "rust"
    return None


def parent_files(path):
    """(module name, the files that can declare it with `mod <name>;`) of a Rust file, or None for a crate root."""
    parts = path.split("/")
    name = parts[-1][:-3]
    folder = parts[:-1]
    if name in ("mod", "lib", "main"):
        name, folder = (parts[-2], parts[:-2]) if len(parts) > 2 else (None, None)
    if not name or not folder:
        return None
    where = "/".join(folder)
    return name, [where + ".rs"] + [where + "/" + root for root in ("mod.rs", "lib.rs", "main.rs")]


def whole_file(path, read):
    """True when each line of the file is test code: a Rust file named tests.rs or under a tests/ folder, a Rust file
    that a `#[cfg(test)] mod <name>;` of its parent declares, on the base side or the head side, and each test_*.py.

    read(side, path): the text of path on the side "base" or "head", or None.
    """
    if language(path) == "python":
        return True
    parts = path.split("/")
    if parts[-1] == "tests.rs" or "tests" in parts[:-1]:
        return True
    found = parent_files(path)
    if not found:
        return False
    name, parents = found
    for parent in parents:
        for side in ("base", "head"):
            text = read(side, parent)
            if text is not None and name in rust_units(text)["test_mods"]:
                return True
    return False


def rust_tokens(text):
    """The tokens of Rust source: (kind, text, line). Comments and white space are left out. A literal is one token."""
    tokens, i, line, n = [], 0, 1, len(text)
    raw = re.compile(r'[bc]?r(#*)"')
    while i < n:
        c = text[i]
        start_line = line
        if c == "\n":
            line += 1
            i += 1
            continue
        if c.isspace():
            i += 1
            continue
        if text.startswith("//", i):
            end = text.find("\n", i)
            i = n if end < 0 else end
            continue
        if text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            line += text.count("\n", i, j)
            i = j
            continue
        found = raw.match(text, i)
        if found:
            end = text.find('"' + found.group(1), found.end())
            j = n if end < 0 else end + 1 + len(found.group(1))
        elif c == '"' or (c in "bc" and text.startswith('"', i + 1)):
            j = i + (1 if c == '"' else 2)
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            j += 1
        elif c == "'" or (c == "b" and text.startswith("'", i + 1)):
            k = i + (1 if c == "'" else 2)
            if k < n and text[k] == "\\":  # an escape: '\n', '\'', '\\', '\u{..}'
                j = text.find("'", k + 2)
                j = n if j < 0 else j + 1
            elif k + 1 < n and text[k + 1] == "'":  # one character: 'a', '{'
                j = k + 2
            else:  # a lifetime or a label: the quote is a token, and the name follows
                tokens.append(("punct", "'", line))
                i = k
                continue
        elif c.isalpha() or c == "_":
            j = i + 1
            while j < n and (text[j].isalnum() or text[j] == "_"):
                j += 1
            tokens.append(("ident", text[i:j], line))
            i = j
            continue
        elif c.isdigit():
            j = i + 1
            while j < n and (text[j].isalnum() or text[j] == "_" or (text[j] == "." and j + 1 < n and text[j + 1].isdigit())):
                j += 1
        else:
            tokens.append(("punct", c, line))
            i += 1
            continue
        tokens.append(("literal", "", start_line))
        line += text.count("\n", i, j)
        i = j
    return tokens


def pairs(tokens):
    """index of each ( [ { -> the index of its closing token, and back. ValueError when they do not match."""
    close = {")": "(", "]": "[", "}": "{"}
    stack, pair = [], {}
    for index, (kind, value, line) in enumerate(tokens):
        if kind != "punct":
            continue
        if value in "([{":
            stack.append(index)
        elif value in close:
            if not stack or tokens[stack[-1]][1] != close[value]:
                raise ValueError("the `%s` on line %d has no opening bracket" % (value, line))
            pair[stack.pop()] = index
    if stack:
        raise ValueError("the `%s` on line %d is not closed" % (tokens[stack[-1]][1], tokens[stack[-1]][2]))
    return pair


def impl_name(values):
    """The type of an `impl` block, from the token texts between `impl` and `{`: `impl<T> Show for Row<T>` gives Row."""
    k = 0
    if values and values[0] == "<":
        depth = 0
        for k, value in enumerate(values):
            if value == "<":
                depth += 1
            elif value == ">" and (k == 0 or values[k - 1] != "-"):
                depth -= 1
                if depth == 0:
                    break
        k += 1
    rest = values[k:]
    if "for" in rest:
        rest = rest[rest.index("for") + 1 :]
    name = None
    for value in rest:
        if re.fullmatch(r"[^\W\d]\w*", value) and value not in ("dyn", "where"):
            name = value
        elif value != ":" or name is None:
            break
    return name or "impl"


def rust_units(text):
    """The items of Rust source that the check of test code needs.

    functions: (path of names, first line, last line) of each `fn` with a body, outside other function bodies.
    containers: (path of names, first line, last line, cfg_test) of each `mod`, `impl` and `trait` with a body.
    test_mods: the names of each `#[cfg(test)] mod <name>;` with no body.
    test_mod_lines: (path of names, first line, last line) of each `#[cfg(test)] mod <name>;` with no body.
    The first line of an item is the line of its first attribute, or of its first word.
    """
    tokens = rust_tokens(text)
    pair = pairs(tokens)
    units = {"functions": [], "containers": [], "test_mods": set(), "test_mod_lines": []}

    def head_end(i, end):
        """The index of the first `{` or `;` at the level of the item that starts at i, or end."""
        while i < end:
            value = tokens[i][1]
            if tokens[i][0] == "punct" and value in "([":
                i = pair[i] + 1
                continue
            if tokens[i][0] == "punct" and value in "{;":
                return i
            i += 1
        return end

    def items(i, end, scope):
        """The items between the tokens i and end, at one level. scope: the names of the containers around them."""
        start = first = None  # the first token of the item, and of its first attribute
        cfg_test = False
        while i < end:
            kind, value, _ = tokens[i]
            punct = kind == "punct"
            if punct and value == "#":
                j = i + 1
                inner = j < end and tokens[j][1] == "!"
                if inner:
                    j += 1
                if j < end and tokens[j][1] == "[":
                    if not inner:  # an inner attribute #![...] belongs to the container, not to the next item
                        first = i if first is None else first
                        if [token[1] for token in tokens[j + 1 : pair[j]]] == ["cfg", "(", "test", ")"]:
                            cfg_test = True
                    i = pair[j] + 1
                    continue
            if start is None:
                start = i
            begin = tokens[first if first is not None else start][2]
            if kind == "ident" and value == "fn" and i + 1 < end and tokens[i + 1][0] == "ident":
                j = head_end(i + 2, end)
                if j < end and tokens[j][1] == "{":
                    units["functions"].append((scope + (tokens[i + 1][1],), begin, tokens[pair[j]][2]))
                    done = pair[j]
                else:  # a declaration with no body, in a trait or an extern block
                    done = min(j, end - 1)
            elif kind == "ident" and value in ("mod", "impl", "trait"):
                j = head_end(i + 1, end)
                if value == "impl":
                    name = impl_name([token[1] for token in tokens[i + 1 : j]])
                else:
                    name = tokens[i + 1][1] if i + 1 < end and tokens[i + 1][0] == "ident" else value
                if j < end and tokens[j][1] == "{":
                    units["containers"].append((scope + (name,), begin, tokens[pair[j]][2], cfg_test))
                    items(j + 1, pair[j], scope + (name,))
                    done = pair[j]
                else:
                    done = min(j, end - 1)
                    if value == "mod" and cfg_test:
                        units["test_mods"].add(name)
                        units["test_mod_lines"].append((scope + (name,), begin, tokens[done][2]))
            elif punct and value in "([":
                i = pair[i] + 1  # no item starts inside, for example in `pub(crate)` or in a type `[u8; 4]`
                continue
            elif punct and value == "{":
                done = pair[i]  # a body that is no item of the list, for example of a struct, a `use` or a macro
            elif punct and value == ";":
                done = i
            else:
                i += 1
                continue
            # The item ends at the token `done`.
            start = first = None
            cfg_test = False
            i = done + 1

    items(0, len(tokens), ())
    return units


def python_units(text):
    """The functions and classes of a Python file, as rust_units gives them. ValueError when it is not Python."""
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        try:
            tree = ast.parse(text)
        except (SyntaxError, ValueError) as error:
            raise ValueError("the file is not Python that the guard can read: %s" % error)
    units = {"functions": [], "containers": [], "test_mods": set(), "test_mod_lines": []}

    def walk(body, scope):
        for node in body:
            if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
                begin = min([decorator.lineno for decorator in node.decorator_list] + [node.lineno])
                if isinstance(node, ast.ClassDef):
                    units["containers"].append((scope + (node.name,), begin, node.end_lineno, False))
                    walk(node.body, scope + (node.name,))
                else:
                    units["functions"].append((scope + (node.name,), begin, node.end_lineno))

    walk(tree.body, ())
    return units


def test_code(kind, whole, text):
    """The test code of one file: (functions, outside, containers).

    functions: name -> text of each function of the test code. The text runs from the comment lines directly above
    the function, over its attributes or decorators, to its last line. A name that is there two times gets `#2`.
    outside: (container, line) of each line of the test code that is in no function and is not blank. container is the
    name of the innermost `mod`, `impl`, `trait` or class around the line, or "".
    containers: the names of the containers of the test code.
    """
    lines = text.split("\n")
    units = python_units(text) if kind == "python" else rust_units(text)
    sep, comment = SEPARATOR[kind], COMMENT[kind]
    if whole:
        regions = [(1, len(lines))]
    else:
        regions = [(begin, last) for _, begin, last, cfg_test in units["containers"] if cfg_test]

    def inside(begin, last):
        return any(low <= begin and last <= high for low, high in regions)

    functions, owned, seen = {}, set(), {}
    for names, begin, last in units["functions"]:
        if not inside(begin, last):
            continue
        while begin > 1 and lines[begin - 2].strip().startswith(comment) and begin - 1 not in owned:
            begin -= 1
        name = sep.join(names)
        seen[name] = seen.get(name, 0) + 1
        if seen[name] > 1:
            name = "%s#%d" % (name, seen[name])
        functions[name] = "\n".join(lines[begin - 1 : last])
        owned.update(range(begin, last + 1))
    boxes = [(sep.join(names), begin, last) for names, begin, last, _ in units["containers"] if inside(begin, last)]
    outside = []
    for number in sorted({n for low, high in regions for n in range(low, high + 1)}):
        if number in owned or not lines[number - 1].strip():
            continue
        around = [(last - begin, name) for name, begin, last in boxes if begin <= number <= last]
        outside.append((min(around)[1] if around else "", lines[number - 1]))
    return functions, outside, {name for name, _, _ in boxes}


def test_mod_declarations(text):
    """name -> text of each `#[cfg(test)] mod <name>;` of Rust source, from its first attribute to its `;`."""
    lines = text.split("\n")
    return {"::".join(names): "\n".join(lines[begin - 1 : last]) for names, begin, last in rust_units(text)["test_mod_lines"]}


def changed_tests(path, read):
    """The changes of the test code of one path: a list of (path, function name or None, what).

    read(side, path): the text of path on the side "base" or "head", or None when it is not there.
    A function of the base that is gone, or whose text differs in the head, gives its name. A line outside a function
    that changed gives None, for the path of the file. A new function is no change. The lines of a container that the
    base does not have, for example a new test class, are new code too. ValueError when the guard cannot read a file.
    A `#[cfg(test)] mod <name>;` of the base that is gone or changed in a file that is not all test code gives None too:
    without it the tests of the file that it declares stop running, and that file shows no change.
    In Python, a new function after a base function of the same name replaces it, so it gives the base name too.
    """
    kind = language(path)
    base = read("base", path)
    if kind is None or base is None:
        return []
    head = read("head", path)
    try:
        whole = whole_file(path, read)
        old_functions, old_outside, old_boxes = test_code(kind, whole, base)
        new_functions, new_outside, _ = test_code(kind, whole, head) if head is not None else ({}, [], set())
        # In a file that is all test code, the declaration is a line of old_outside already.
        declares = kind == "rust" and not whole
        old_mods = test_mod_declarations(base) if declares else {}
        new_mods = test_mod_declarations(head) if declares and head is not None else {}
    except ValueError as error:
        raise ValueError("%s: %s" % (path, error))
    changes = []
    for name in sorted(old_functions):
        if name not in new_functions:
            changes.append((path, name, "gone"))
        elif new_functions[name] != old_functions[name]:
            changes.append((path, name, "changed"))
    if old_outside != [(box, line) for box, line in new_outside if box == "" or box in old_boxes]:
        changes.append((path, None, "outside"))
    if any(new_mods.get(name) != text for name, text in old_mods.items()):
        changes.append((path, None, "module"))
    if kind == "python":
        # A later `def` with the same name in the same class or module replaces the earlier one at run time. So a
        # base function that the head has more times than the base has changed, also when its own text did not.
        # (Rust: the compiler rejects two functions with one name in one scope.)
        reported = {name for _, name, _ in changes}
        for name in sorted(old_functions):
            if "#" in name or name in reported:
                continue
            if count_names(new_functions, name) > count_names(old_functions, name):
                changes.append((path, name, "shadowed"))
    return changes


def count_names(functions, name):
    """How many times a function of that name is in functions: as name, name#2, name#3 ..."""
    return sum(1 for key in functions if key == name or key.startswith(name + "#"))


def test_changes(paths, read):
    """changed_tests of each path, in the order of the paths."""
    changes = []
    for path in sorted(set(paths)):
        changes += changed_tests(path, read)
    return changes


def unnamed(changes, names):
    """The changes that the names of the line `Tests that may change:` do not cover.

    A function is covered by its full name, for example `TicketTest.test_good_body` or `tests::parses`, or by its
    last part, `test_good_body` or `parses`. A line outside a function is covered by the path of its file.
    """
    names = set(names)
    left = []
    for path, name, what in changes:
        if name is None:
            covered = path in names
        else:
            covered = name in names or re.split(r"::|\.", name)[-1].split("#")[0] in names
        if not covered:
            left.append((path, name, what))
    return left


def listing(changes):
    """One line for each change, for a person."""
    words = {
        "gone": "it is gone",
        "changed": "its text changed",
        "outside": "a line of test code outside a function changed",
        "module": "a `#[cfg(test)] mod <name>;` of the base is gone or changed, so the tests of the file that it declares can stop",
        "failed": "it fails on the code of the candidate",
        "shadowed": "a new function with the same name comes after it and replaces it at run time",
    }
    return "\n".join(
        "- `%s` in %s: %s" % (name, path, words[what]) if name else "- `%s`: %s" % (path, words[what]) for path, name, what in changes
    )


# ---- The guard in a pull request. ----


def git(*args):
    done = subprocess.run(["git"] + list(args), capture_output=True)
    return done.returncode, done.stdout.decode("utf-8", "replace"), done.stderr.decode("utf-8", "replace")


def must_git(*args):
    code, out, err = git(*args)
    if code != 0:
        raise RuntimeError("git %s: exit code %d: %s" % (args[0], code, err.strip()[-300:]))
    return out


def show(rev, path):
    """The text of path in rev, or None when rev does not have it."""
    if git("cat-file", "-e", "%s:%s" % (rev, path))[0] != 0:
        return None
    return must_git("show", "%s:%s" % (rev, path))


def pull_request_body():
    path = os.environ.get("GITHUB_EVENT_PATH")
    if not path:
        raise RuntimeError("GITHUB_EVENT_PATH is not set, so the guard cannot read the body of the pull request")
    with open(path, encoding="utf-8") as f:
        event = json.load(f)
    return (event.get("pull_request") or {}).get("body") or ""


def ticket_body(number):
    path = os.environ.get("GUARD_TICKET_FILE")
    if path:
        with open(path, encoding="utf-8") as f:
            ticket = json.load(f)
        if ticket.get("number") != number:
            raise RuntimeError("GUARD_TICKET_FILE has the ticket #%s, and the pull request closes #%d" % (ticket.get("number"), number))
        return ticket.get("body") or ""
    repo = os.environ.get("GITHUB_REPOSITORY")
    if not repo:
        raise RuntimeError("neither GUARD_TICKET_FILE nor GITHUB_REPOSITORY is set, so the guard cannot read ticket #%d" % number)
    done = subprocess.run(["gh", "api", "repos/%s/issues/%d" % (repo, number)], capture_output=True)
    if done.returncode != 0:
        raise RuntimeError("gh api could not read ticket #%d: %s" % (number, done.stderr.decode("utf-8", "replace").strip()[-300:]))
    issue = json.loads(done.stdout.decode("utf-8", "replace"))
    if "pull_request" in issue:
        raise RuntimeError("#%d is a pull request, not a ticket" % number)
    # Any GitHub user can open an issue. Only an issue of a person with access to the repo can allow a change of
    # test code, and only such a person (or its author) can edit its body.
    association = issue.get("author_association")
    if association not in TRUSTED_AUTHORS:
        raise RuntimeError(
            "ticket #%d is by %s (author_association %s). Only a ticket of the owner, a member or a collaborator can "
            "name tests that may change" % (number, (issue.get("user") or {}).get("login") or "an unknown user", association)
        )
    return issue.get("body") or ""


def check_tests(changes, body, read_ticket):
    """The problems of the test code of a pull request. changes: from test_changes. body: of the pull request."""
    if not changes:
        return []
    numbers = closes(body)
    if not numbers:
        return [
            "guard: this pull request changes test code, and its body has no `Closes #<n>`. The ticket must name the changes:\n"
            + listing(changes)
        ]
    if len(numbers) > 1:
        return ["guard: this pull request changes test code, and its body closes more than one ticket: %s" % ", ".join("#%d" % n for n in numbers)]
    if read_ticket is None:
        print(
            "guard: the ticket is not read here (%s=1). The guard of guard.yml checks these changes against ticket #%d:\n%s"
            % (SKIP_TICKET, numbers[0], listing(changes))
        )
        return []
    try:
        names, errors = may_change(read_ticket(numbers[0]))
    except (OSError, ValueError, RuntimeError) as error:
        return ["guard: %s" % error]
    if errors:
        return ["guard: ticket #%d: %s" % (numbers[0], error) for error in errors]
    left = unnamed(changes, names)
    if left:
        return [
            "guard: this pull request changes test code that ticket #%d does not name on its line `%s`:\n%s"
            % (numbers[0], MAY_CHANGE, listing(left))
        ]
    return []


def main(argv):
    if len(argv) != 2:
        print("usage: guard.py <base ref>", file=sys.stderr)
        return 2
    base = argv[1]
    problems = []
    try:
        # The counts are compared with the merge base, not with the tip of the base branch. A count that the base
        # branch raised after the fork is no change of this pull request, and git keeps it in the merge. A count line
        # that both sides changed is a conflict, and its resolution is a new head that is judged again.
        fork = must_git("merge-base", base, "HEAD").strip()
        for path, columns in COUNT_FILES:
            problems += check_counts(path, columns, show(fork, path), show("HEAD", path))
        changed = must_git("-c", "core.quotePath=false", "diff", "--no-renames", "--name-only", "-z", "%s...HEAD" % base)
        revs = {"base": fork, "head": "HEAD"}
        try:
            changes = test_changes([path for path in changed.split("\0") if path], lambda side, path: show(revs[side], path))
            # The fast signal of ci.yml runs the guard.sh of the pull request, so it gets no token, and it reads no ticket.
            read_ticket = None if os.environ.get(SKIP_TICKET) == "1" else ticket_body
            problems += check_tests(changes, pull_request_body() if changes else "", read_ticket)
        except ValueError as error:
            problems.append("guard: the guard cannot read the test code: %s" % error)
    except (OSError, RuntimeError) as error:
        problems.append("guard: %s" % error)
    for problem in problems:
        print(problem, file=sys.stderr)
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
