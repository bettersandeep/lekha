"""Tests for the lock of one Qodo local review at a time on this machine, across all lanes (ticket #233).

The real lock of runner.review_lock on a file of the test, and a real child process in place of `qodo review`.
No network, gh, docker, git or qodo.

Run: python3 -m unittest discover -s yantra -p 'test_*.py'
"""
import contextlib
import fcntl
import io
import os
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import runner  # noqa: E402

# A stand-in for `qodo review`. It writes a line at its start, with the time and `held` when a second open file of
# the lock path cannot take the lock (the runner holds it) or `free`, and a line at its end. Then it prints a result.
FAKE_REVIEW = """import fcntl, os, sys, time
times, lock, delay, result, code = sys.argv[1:6]
fd = os.open(lock, os.O_RDWR | os.O_CREAT)
try:
    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    held = "free"
    fcntl.flock(fd, fcntl.LOCK_UN)
except BlockingIOError:
    held = "held"
os.close(fd)
with open(times, "a") as f:
    f.write("start %r " % time.time() + held + "\\n")
time.sleep(float(delay))
with open(times, "a") as f:
    f.write("end %r\\n" % time.time())
with open(result) as f:
    sys.stdout.write(f.read())
sys.exit(int(code))
"""

# A stand-in for `qodo review` that does not end by itself. It writes its pid to the file argv[1].
QODO_THAT_STAYS = """import os, sys, time
with open(sys.argv[1] + ".new", "w") as f:
    f.write(str(os.getpid()))
os.rename(sys.argv[1] + ".new", sys.argv[1])
time.sleep(60)
"""

# A runner that holds the lock and runs QODO_THAT_STAYS with sh, as local_review runs qodo.
RUNNER_WITH_QODO = """import sys
sys.path.insert(0, sys.argv[1])
import runner
runner.REVIEW_LOCK = sys.argv[2]
with runner.review_lock(print):
    runner.sh([sys.executable, "-c", sys.argv[3], sys.argv[4]], timeout=120)
"""

# A stand-in for `qodo review` that ends and leaves a process behind, with each open file that it can inherit.
# It writes the pid of that process to the file argv[1].
QODO_THAT_LEAVES_A_PROCESS = """import subprocess, sys
left = subprocess.Popen(
    [sys.executable, "-c", "import time; time.sleep(60)"],
    stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, close_fds=False,
)
with open(sys.argv[1], "w") as f:
    f.write(str(left.pid))
"""


def kill(pid):
    try:
        os.kill(pid, signal.SIGKILL)
    except OSError:
        pass


def issue(number):
    return {"number": number, "title": "t", "url": "u", "body": "", "state": "OPEN", "labels": []}


class ReviewLockTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        names = ("STATE", "REVIEW_LOCK", "REVIEW_LOCK_WAIT_S", "REVIEW_LOCK_POLL_S", "LOCAL_REVIEW_LIMIT_S", "local_review_command")
        for name in names:
            self.addCleanup(setattr, runner, name, getattr(runner, name))
        runner.STATE = os.path.join(folder.name, "state")
        runner.REVIEW_LOCK = os.path.join(folder.name, "shared", "qodo-review.lock")  # its folder is not there yet
        # Small limits for a test.
        runner.REVIEW_LOCK_WAIT_S = 20
        runner.REVIEW_LOCK_POLL_S = 0.05
        runner.LOCAL_REVIEW_LIMIT_S = 20
        self.folder = folder.name
        self.times = os.path.join(folder.name, "times.txt")
        self.delay, self.code, self.result = 0.3, 0, "local-review-clean.json"
        runner.local_review_command = lambda url, context, full: [
            sys.executable,
            "-c",
            FAKE_REVIEW,
            self.times,
            runner.REVIEW_LOCK,
            str(self.delay),
            os.path.join(HERE, "testdata", self.result),
            str(self.code),
        ]

    def make_run(self, number=13):
        run = runner.Run(issue(number))  # each number has its own branch, so its own run directory
        os.makedirs(run.clone)
        run.review_copy = lambda tree: run.clone
        return run

    def review_lines(self):
        """The lines of the stand-in for qodo, split: ["start", time, "held" or "free"] or ["end", time]."""
        if not os.path.exists(self.times):
            return []
        with open(self.times, encoding="utf-8") as f:
            return [line.split() for line in f.read().splitlines()]

    def log_lines(self, run, part):
        with open(run.logpath, encoding="utf-8") as f:
            return [line for line in f.read().splitlines() if part in line]

    def other_lane(self):
        """A second open file of the lock path, as another lane has it, with the lock taken. Return its fd."""
        os.makedirs(os.path.dirname(runner.REVIEW_LOCK), exist_ok=True)
        fd = os.open(runner.REVIEW_LOCK, os.O_RDWR | os.O_CREAT)
        self.addCleanup(os.close, fd)
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return fd

    def assert_free(self):
        """BlockingIOError when a review still holds the lock."""
        fd = os.open(runner.REVIEW_LOCK, os.O_RDWR)
        try:
            fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
        finally:
            os.close(fd)

    def test_two_reviews_that_start_at_the_same_time_run_one_after_the_other(self):
        runs = [self.make_run(13), self.make_run(14)]
        start = threading.Barrier(2)
        results, errors = {}, []

        def review(run):
            start.wait()
            try:
                results[run.number] = run.local_review(["first"], [], "tree")
            except BaseException as error:  # the main thread of the test reports it
                errors.append(error)

        threads = [threading.Thread(target=review, args=(run,)) for run in runs]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(60)
        self.assertEqual((errors, results), ([], {13: [], 14: []}))
        lines = self.review_lines()
        self.assertEqual([line[0] for line in lines], ["start", "end", "start", "end"])
        self.assertGreaterEqual(float(lines[2][1]), float(lines[1][1]))  # the second starts after the end of the first
        self.assertEqual([lines[0][2], lines[2][2]], ["held", "held"])  # each one ran with the lock held
        waited = [run.number for run in runs if self.log_lines(run, " seconds for the lock " + runner.REVIEW_LOCK)]
        self.assertEqual(len(waited), 1, waited)  # the run that came second wrote its wait to run.log
        self.assert_free()

    def test_a_review_that_fails_lets_the_lock_go(self):
        # An exit code that is not 0 with no result.
        self.code, self.result = 1, "local-review-no-changes.json"
        with self.assertRaises(runner.NeedsHuman) as stop:
            self.make_run(13).local_review(["first"], [], "tree")
        self.assertIn("did not run, or the runner cannot read its result", str(stop.exception))
        self.assert_free()
        # The time limit.
        self.code, self.result, self.delay = 0, "local-review-clean.json", 5
        runner.LOCAL_REVIEW_LIMIT_S = 1
        with self.assertRaises(runner.NeedsHuman) as stop:
            self.make_run(14).local_review(["first"], [], "tree")
        self.assertIn("timeout after 1 seconds", str(stop.exception))
        self.assert_free()
        self.assertEqual([line[2] for line in self.review_lines() if line[0] == "start"], ["held", "held"])
        # A stop of the runner during the review: Ctrl-C, or SIGTERM, which the runner makes an exit.
        run = self.make_run(15)

        def stopped(cmd, cwd=None, timeout=300, env=None):
            self.assertRaises(BlockingIOError, self.assert_free)  # held during the review
            raise KeyboardInterrupt

        run.sh = stopped
        with self.assertRaises(KeyboardInterrupt):
            run.local_review(["first"], [], "tree")
        self.assert_free()

    def test_the_wait_does_not_count_toward_the_review_limit(self):
        runner.LOCAL_REVIEW_LIMIT_S = 1
        self.delay = 0.6
        fd = self.other_lane()
        # The other lane ends its review after 1.5 seconds: longer than the limit of one review.
        release = threading.Timer(1.5, fcntl.flock, args=(fd, fcntl.LOCK_UN))
        release.start()
        self.addCleanup(release.join)
        run = self.make_run()
        self.assertEqual(run.local_review(["first"], [], "tree"), [])  # complete, and not stopped by the limit
        waited = self.log_lines(run, "local review 1, try 1, with --full: waited ")
        self.assertEqual(len(waited), 1)
        self.assertTrue(waited[0].endswith(" seconds for the lock " + runner.REVIEW_LOCK), waited[0])
        self.assertGreaterEqual(float(waited[0].split(" waited ")[1].split()[0]), 1.4)
        # The seconds of the review do not have the wait in them.
        self.assertEqual(len(self.log_lines(run, "local review 1, try 1, with --full: 0 seconds, complete: ")), 1)

    def test_a_review_with_no_wait_writes_no_wait(self):
        run = self.make_run()
        self.assertEqual(run.local_review(["first"], [], "tree"), [])
        self.assertEqual(self.log_lines(run, "for the lock"), [])

    def test_the_wait_has_a_limit_and_the_run_needs_a_human(self):
        runner.REVIEW_LOCK_WAIT_S = 0.3
        self.other_lane()
        for name in ("add_comment", "add_label", "remove_label"):
            self.addCleanup(setattr, runner, name, getattr(runner, name))
        comments, labels = [], []
        runner.add_comment = lambda number, text: comments.append(text) or (0, "", "")
        runner.add_label = lambda number, label: labels.append(label) or (0, "", "")
        runner.remove_label = lambda number, label: (0, "", "")
        run = self.make_run()
        with self.assertRaises(runner.NeedsHuman) as stop:
            run.local_review(["first"], [], "tree")
        note = str(stop.exception)
        self.assertIn("the Qodo local review did not start: another run held the lock file %s " % runner.REVIEW_LOCK, note)
        self.assertEqual(self.review_lines(), [])  # qodo did not start
        with contextlib.redirect_stdout(io.StringIO()):
            run.finish(False, note)
        self.assertEqual(labels, ["needs-human"])
        self.assertIn(runner.REVIEW_LOCK, comments[-1])

    def test_the_lock_goes_when_the_runner_process_dies(self):
        script = (
            "import sys, time\nsys.path.insert(0, sys.argv[1])\nimport runner\nrunner.REVIEW_LOCK = sys.argv[2]\n"
            "with runner.review_lock(print):\n    print('held', flush=True)\n    time.sleep(60)\n"
        )
        child = subprocess.Popen([sys.executable, "-c", script, HERE, runner.REVIEW_LOCK], stdout=subprocess.PIPE, text=True)
        self.addCleanup(child.stdout.close)
        self.addCleanup(child.wait)
        self.addCleanup(child.kill)
        self.assertEqual(child.stdout.readline(), "held\n")
        self.assertRaises(BlockingIOError, self.assert_free)
        child.kill()  # SIGKILL: no code of the runner runs after it
        child.wait()
        self.assert_free()

    def wait_free(self, seconds=10):
        """Wait until no process holds the lock: a process that gets SIGKILL closes its files a moment later."""
        end = time.monotonic() + seconds
        while True:
            try:
                return self.assert_free()
            except BlockingIOError:
                if time.monotonic() >= end:
                    raise
                time.sleep(0.05)

    def read_pid(self, path, seconds=20):
        end = time.monotonic() + seconds
        while not os.path.exists(path):
            self.assertLess(time.monotonic(), end, "no pid in %s" % path)
            time.sleep(0.05)
        with open(path, encoding="utf-8") as f:
            return int(f.read())

    def test_qodo_keeps_the_lock_when_the_runner_dies_during_the_review(self):
        pidfile = os.path.join(self.folder, "qodo.pid")
        args = [sys.executable, "-c", RUNNER_WITH_QODO, HERE, runner.REVIEW_LOCK, QODO_THAT_STAYS, pidfile]
        child = subprocess.Popen(args, stdout=subprocess.DEVNULL)
        self.addCleanup(child.wait)
        self.addCleanup(child.kill)
        qodo = self.read_pid(pidfile)
        self.addCleanup(kill, qodo)
        self.assertRaises(BlockingIOError, self.assert_free)
        child.kill()  # SIGKILL: the runner cannot stop qodo, which runs in a process group of its own
        child.wait()
        self.assertRaises(BlockingIOError, self.assert_free)  # qodo still runs, so no other lane starts a review
        kill(qodo)
        self.wait_free()

    def test_a_process_that_the_review_left_behind_does_not_keep_the_lock(self):
        pidfile = os.path.join(self.folder, "left.pid")
        with runner.review_lock(print):
            code, out, err = runner.sh([sys.executable, "-c", QODO_THAT_LEAVES_A_PROCESS, pidfile], timeout=20)
        self.addCleanup(kill, self.read_pid(pidfile))
        self.assertEqual((code, err), (0, ""))
        self.wait_free(5)

    def test_a_command_after_the_review_gets_no_open_file_of_the_lock(self):
        with self.assertRaises(KeyboardInterrupt):
            with runner.review_lock(print):
                self.assertEqual(len(runner.HELD_REVIEW_LOCK.fds), 1)
                raise KeyboardInterrupt
        self.assertEqual(runner.HELD_REVIEW_LOCK.fds, ())
        # A command after the review that leaves a process behind: that process does not hold the lock.
        pidfile = os.path.join(self.folder, "left.pid")
        self.assertEqual(runner.sh([sys.executable, "-c", QODO_THAT_LEAVES_A_PROCESS, pidfile], timeout=20)[0], 0)
        self.addCleanup(kill, self.read_pid(pidfile))
        self.assert_free()

    def test_the_path_of_the_lock_does_not_depend_on_the_state(self):
        script = "import sys\nsys.path.insert(0, sys.argv[1])\nimport runner\nprint(runner.STATE)\nprint(runner.REVIEW_LOCK)\n"
        printed = []
        with tempfile.TemporaryDirectory() as one, tempfile.TemporaryDirectory() as two:
            for state in (one, two):
                env = dict(os.environ, YANTRA_STATE=state)
                done = subprocess.run([sys.executable, "-c", script, HERE], env=env, capture_output=True, text=True, check=True)
                printed.append(done.stdout.splitlines())
        self.assertNotEqual(printed[0][0], printed[1][0])  # two lanes: two state directories
        self.assertEqual(printed[0][1], printed[1][1])  # one lock file
        self.assertEqual(printed[0][1], os.path.expanduser("~/.local/state/yantra-qodo-review.lock"))
        with open(os.path.join(HERE, "README.md"), encoding="utf-8") as f:
            self.assertIn("`~/.local/state/yantra-qodo-review.lock`, `REVIEW_LOCK` in `runner.py`", f.read())


if __name__ == "__main__":
    unittest.main()
