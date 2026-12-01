"""Tests of the review lock of runner.py (#233): one Qodo local review at a time on this machine, across all lanes.

Each test uses a lock file in a temporary folder, never runner.REVIEW_LOCK of the machine, so a lane that runs
cannot make a test wait. qodo is a stand-in.

Run: python3 -m unittest discover -s yantra -p 'test_*.py'
"""
import fcntl
import os
import shlex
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

CLEAN = os.path.join(HERE, "testdata", "local-review-clean.json")  # a real complete answer of `qodo review --json`


def clean_answer():
    with open(CLEAN, encoding="utf-8") as f:
        return 0, f.read(), ""


def issue(number):
    return {"number": number, "title": "t", "url": "u", "body": "", "state": "OPEN", "labels": []}


def take(path):
    """Take the lock as another lane does, and return its file descriptor. Closing it lets the lock go."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    fd = os.open(path, os.O_RDWR | os.O_CREAT, 0o600)
    fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    return fd


def held(path):
    """True when something else holds the lock: another lane cannot take it at once."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    fd = os.open(path, os.O_RDWR | os.O_CREAT, 0o600)
    try:
        fcntl.flock(fd, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        return True
    finally:
        os.close(fd)
    return False


def kill_group(pid_file):
    """Kill the process group of the pid in pid_file, when there is one."""
    try:
        with open(pid_file, encoding="utf-8") as f:
            os.killpg(int(f.read().strip()), signal.SIGKILL)
    except (OSError, ValueError):
        pass


# One lane: a runner process that runs its local review, with qodo from PATH.
LANE = """
import os, sys
here, state, lock = sys.argv[1:]
sys.path.insert(0, here)
import runner
runner.STATE = state
runner.REVIEW_LOCK = lock
run = runner.Run({"number": 13, "title": "t", "url": "u", "body": "", "state": "OPEN", "labels": []})
os.makedirs(run.clone)
run.review_copy = lambda tree: run.clone
run.local_review(["c"], [], "tree")
"""


class ReviewLockTest(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name
        names = ("STATE", "REVIEW_LOCK", "REVIEW_LOCK_WAIT_S", "REVIEW_LOCK_POLL_S", "LOCAL_REVIEW_LIMIT_S", "KILL_DRAIN_S")
        for name in names:
            self.addCleanup(setattr, runner, name, getattr(runner, name, None))
        runner.STATE = os.path.join(self.folder, "state")
        # the folder of the lock does not exist yet: the runner makes it
        self.lock = runner.REVIEW_LOCK = os.path.join(self.folder, "locks", "review.lock")
        runner.REVIEW_LOCK_POLL_S = 0.05

    def run_of(self, number, review):
        """A Run whose `qodo review` gives review(timeout)."""
        run = runner.Run(issue(number))
        run.review_copy = lambda tree: run.clone
        run.sh = lambda cmd, cwd=None, timeout=300, env=None: review(timeout)
        return run

    def log_of(self, run):
        with open(run.logpath, encoding="utf-8") as f:
            return f.read()

    def test_two_reviews_that_start_at_the_same_time_run_one_after_the_other(self):
        spans = []

        def review(timeout):
            begin = time.monotonic()
            time.sleep(0.5)
            spans.append((begin, time.monotonic()))
            return clean_answer()

        runs = [self.run_of(number, review) for number in (13, 14)]
        go = threading.Barrier(2)
        errors = []

        def lane(run):
            go.wait()
            try:
                run.local_review(["c"], [], "tree")
            except BaseException as error:
                errors.append(error)

        threads = [threading.Thread(target=lane, args=(run,), daemon=True) for run in runs]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join(20)
        self.assertEqual(errors, [])
        self.assertEqual(len(spans), 2)
        first, second = sorted(spans)
        self.assertLessEqual(first[1], second[0], "the two reviews ran at the same time")
        # the lane that waited writes its wait to run.log
        waits = [run for run in runs if "waited" in self.log_of(run) and self.lock in self.log_of(run)]
        self.assertEqual(len(waits), 1)

    def test_a_review_that_fails_or_times_out_lets_the_lock_go(self):
        answers = (
            lambda: (1, "", "qodo: not logged in"),  # the review fails
            lambda: runner.sh(["sleep", "5"], timeout=1),  # the review passes its time limit
        )
        for number, answer in enumerate(answers, 13):
            during = []

            def review(timeout):
                during.append(held(self.lock))
                return answer()

            run = self.run_of(number, review)
            with self.assertRaises(runner.NeedsHuman):
                run.local_review(["c"], [], "tree")
            self.assertEqual(during, [True], "the runner did not hold the lock during the review")
            self.assertFalse(held(self.lock), "the lock stays after the review ended")

    def test_the_wait_for_the_lock_does_not_count_toward_the_review_limit(self):
        runner.LOCAL_REVIEW_LIMIT_S = 1
        other = take(self.lock)  # another lane reviews for 1.5 seconds: longer than the limit of a review
        released = []

        def release():
            time.sleep(1.5)
            released.append(time.monotonic())
            os.close(other)

        threading.Thread(target=release, daemon=True).start()
        calls = []

        def review(timeout):
            calls.append((time.monotonic(), timeout))
            # the review itself takes 0.5 seconds: inside the limit only when the wait does not count
            return runner.sh(["sh", "-c", 'sleep 0.5; cat "$0"', CLEAN], timeout=timeout)

        run = self.run_of(13, review)
        run.local_review(["c"], [], "tree")
        self.assertEqual(len(calls), 1)
        began, timeout = calls[0]
        self.assertGreaterEqual(began, released[0], "the review did not wait for the lock")
        self.assertEqual(timeout, 1)
        log = self.log_of(run)
        self.assertIn("waited", log)
        self.assertIn(self.lock, log)
        self.assertIn("try 1, with --full: 0 seconds, complete", log)  # the seconds of the review have no wait in them

    def test_a_wait_at_its_limit_ends_the_run_at_needs_human_and_names_the_lock_file(self):
        runner.REVIEW_LOCK_WAIT_S = 0.3
        self.addCleanup(os.close, take(self.lock))  # another lane holds the lock for the whole test
        calls = []
        run = self.run_of(13, lambda timeout: calls.append(timeout) or clean_answer())
        began = time.monotonic()
        with self.assertRaises(runner.NeedsHuman) as stop:
            run.local_review(["c"], [], "tree")
        self.assertLess(time.monotonic() - began, 5)
        self.assertIn(self.lock, str(stop.exception))
        self.assertEqual(calls, [], "qodo review started without the lock")

    def test_a_killed_runner_lets_the_lock_go_at_once_and_its_review_does_not_hold_it(self):
        bin_dir = os.path.join(self.folder, "bin")
        os.makedirs(bin_dir)
        pid_file = os.path.join(self.folder, "qodo.pid")
        qodo = os.path.join(bin_dir, "qodo")
        with open(qodo, "w", encoding="utf-8") as f:
            f.write("#!/bin/sh\necho $$ > %s.tmp && mv %s.tmp %s\nexec sleep 30\n" % ((shlex.quote(pid_file),) * 3))
        os.chmod(qodo, 0o755)
        self.addCleanup(kill_group, pid_file)  # the stand-in of qodo has a process group of its own
        env = dict(os.environ, PATH=bin_dir + os.pathsep + os.environ.get("PATH", ""))
        errors = os.path.join(self.folder, "lane.err")
        with open(errors, "w", encoding="utf-8") as err:
            lane = subprocess.Popen(
                [sys.executable, "-c", LANE, HERE, runner.STATE, self.lock], env=env, stdout=err, stderr=err
            )
        self.addCleanup(lane.wait)
        self.addCleanup(lambda: lane.poll() is None and lane.kill())
        for _ in range(300):
            if os.path.exists(pid_file) or lane.poll() is not None:
                break
            time.sleep(0.05)
        with open(errors, encoding="utf-8") as f:
            self.assertTrue(os.path.exists(pid_file), "the review did not start: %s" % f.read()[-2000:])
        with open(pid_file, encoding="utf-8") as f:
            review = int(f.read())
        self.assertTrue(held(self.lock), "the runner does not hold the lock during the review")
        os.kill(lane.pid, signal.SIGKILL)  # the runner dies during the review
        lane.wait()
        os.kill(review, 0)  # the review still runs: ProcessLookupError when it is gone
        self.assertFalse(held(self.lock), "the lock stays with the review after the runner died")

    def test_after_the_time_limit_a_child_that_keeps_the_pipe_open_does_not_hold_the_runner(self):
        runner.KILL_DRAIN_S = 1
        pid_file = os.path.join(self.folder, "child.pid")
        child = os.path.join(self.folder, "child.py")
        with open(child, "w", encoding="utf-8") as f:
            # it leaves the process group of the command, so the kill of the group misses it, and it keeps stdout open
            f.write("import os, sys, time\nos.setsid()\nopen(sys.argv[1], 'w').write(str(os.getpid()))\ntime.sleep(30)\n")
        self.addCleanup(kill_group, pid_file)
        cmd = ["sh", "-c", '"$0" "$1" "$2" & wait', sys.executable, child, pid_file]
        result = []
        thread = threading.Thread(target=lambda: result.append(runner.sh(cmd, timeout=1)), daemon=True)
        thread.start()
        thread.join(10)
        self.assertFalse(thread.is_alive(), "runner.sh waits for the output of a child that left the process group")
        self.assertEqual(result[0][0], 124)
        with open(pid_file, encoding="utf-8") as f:
            os.kill(int(f.read()), 0)  # the child was still there: the case of the test happened

    def test_the_lock_path_comes_from_runner_and_does_not_depend_on_yantra_state(self):
        paths = set()
        script = "import sys; sys.path.insert(0, sys.argv[1]); import runner; print(runner.REVIEW_LOCK)"
        for lane in ("yantra", "yantra-b"):
            done = subprocess.run(
                [sys.executable, "-c", script, HERE],
                env=dict(os.environ, YANTRA_STATE=os.path.join(self.folder, lane)),
                capture_output=True,
                text=True,
                timeout=60,
            )
            self.assertEqual(done.returncode, 0, done.stderr[-2000:])
            paths.add(done.stdout.strip())
        self.assertEqual(paths, {os.path.expanduser("~/.local/state/yantra-review.lock")})
        with open(os.path.join(HERE, "README.md"), encoding="utf-8") as f:
            self.assertIn("`~/.local/state/yantra-review.lock`", f.read())


if __name__ == "__main__":
    unittest.main()
