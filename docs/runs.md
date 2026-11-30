# Each run of the runner

This file lists each finished run of the yantra runner from 28 Nov to the morning of 30 Nov 2026 (UTC).
A run is one ticket that the runner took with nobody in the session: one coding agent, the review before the commit, the checks, the pull request, the review of the pull request, and a stop.

- Finished runs: **28**, on 24 tickets.
- End state `ready-for-human`: **12**.
- End state `needs-human`: **16**.
- Pull requests that the runner merged: 0. The runner has no merge step.

The runner stopped and asked a person in 16 of 28 runs.
That is what it is for: each stop below has a reason, and a person decided what came next.

## Why the runner stopped

| Runs | Reason for `needs-human` |
|---|---|
| 7 | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding |
| 4 | The review before the commit still had an open finding at Medium or higher, and no fix round was left |
| 3 | The review of the pull request still had an open finding at Medium or higher, and no fix round was left |
| 1 | The runner could not read the answer of a Qodo review, so it did not count it as clean |
| 1 | The coding agent ended with an error |

## What a person did after a stop

- Changed the ticket and started it again: tickets #45, #77, #79 ran two or three times.
- Closed the pull request and wrote a smaller ticket: ticket #87.
- Read the open finding, wrote the decision on the pull request, and merged.
- Finished by hand after all checks passed, when the runner itself had the defect. The defect of the runner then got its own pull request.

## The runs

Times are UTC. Lane A is the scheduled runner. Lane B is a second runner with its own state folder, for tickets that touch other files.
"Agent starts" counts the coding agent: 1 for the work, and 1 more for each fix round. "Reviews" counts Qodo's reviews before a commit.
The last column is the pull request of the ticket and its state today. A run that stopped before its first commit made no pull request: the pull request then comes from a later run of the same ticket.

| Start | Ticket | Lane | Agent starts | Reviews | End state | Reason | Pull request of the ticket |
|---|---|---|---|---|---|---|---|
| 28 Nov, 02:16 | [#20](https://github.com/bettersandeep/lekha/issues/20) | A | 1 | 0 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#23](https://github.com/bettersandeep/lekha/pull/23), merged |
| 28 Nov, 02:42 | [#24](https://github.com/bettersandeep/lekha/issues/24) | A | 1 | 0 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#30](https://github.com/bettersandeep/lekha/pull/30), merged |
| 28 Nov, 02:57 | [#13](https://github.com/bettersandeep/lekha/issues/13) | A | 2 | 0 | `needs-human` | The review of the pull request still had an open finding at Medium or higher, and no fix round was left | [#33](https://github.com/bettersandeep/lekha/pull/33), merged |
| 28 Nov, 08:19 | [#45](https://github.com/bettersandeep/lekha/issues/45) | A | 2 | 1 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#56](https://github.com/bettersandeep/lekha/pull/56), merged |
| 28 Nov, 09:58 | [#45](https://github.com/bettersandeep/lekha/issues/45) | A | 2 | 1 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#56](https://github.com/bettersandeep/lekha/pull/56), merged |
| 28 Nov, 10:19 | [#45](https://github.com/bettersandeep/lekha/issues/45) | A | 3 | 2 | `needs-human` | The runner could not read the answer of a Qodo review, so it did not count it as clean | [#56](https://github.com/bettersandeep/lekha/pull/56), merged |
| 28 Nov, 10:59 | [#53](https://github.com/bettersandeep/lekha/issues/53) | A | 2 | 2 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#62](https://github.com/bettersandeep/lekha/pull/62), merged |
| 28 Nov, 21:07 | [#65](https://github.com/bettersandeep/lekha/issues/65) | A | 3 | 3 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#70](https://github.com/bettersandeep/lekha/pull/70), merged |
| 28 Nov, 21:39 | [#69](https://github.com/bettersandeep/lekha/issues/69) | A | 3 | 2 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#75](https://github.com/bettersandeep/lekha/pull/75), merged |
| 28 Nov, 22:15 | [#73](https://github.com/bettersandeep/lekha/issues/73) | A | 2 | 1 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#76](https://github.com/bettersandeep/lekha/pull/76), merged |
| 28 Nov, 22:50 | [#74](https://github.com/bettersandeep/lekha/issues/74) | A | 2 | 1 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#78](https://github.com/bettersandeep/lekha/pull/78), merged |
| 28 Nov, 23:19 | [#77](https://github.com/bettersandeep/lekha/issues/77) | A | 2 | 1 | `needs-human` | The coding agent ended with an error | [#84](https://github.com/bettersandeep/lekha/pull/84), merged |
| 29 Nov, 01:59 | [#67](https://github.com/bettersandeep/lekha/issues/67) | A | 2 | 2 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#80](https://github.com/bettersandeep/lekha/pull/80), merged |
| 29 Nov, 02:20 | [#68](https://github.com/bettersandeep/lekha/issues/68) | A | 3 | 3 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#81](https://github.com/bettersandeep/lekha/pull/81), merged |
| 29 Nov, 02:47 | [#77](https://github.com/bettersandeep/lekha/issues/77) | A | 2 | 2 | `needs-human` | The review before the commit still had an open finding at Medium or higher, and no fix round was left | [#84](https://github.com/bettersandeep/lekha/pull/84), merged |
| 29 Nov, 14:20 | [#58](https://github.com/bettersandeep/lekha/issues/58) | A | 1 | 1 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#88](https://github.com/bettersandeep/lekha/pull/88), merged |
| 29 Nov, 14:33 | [#87](https://github.com/bettersandeep/lekha/issues/87) | A | 3 | 3 | `needs-human` | The review before the commit still had an open finding at Medium or higher, and no fix round was left | [#89](https://github.com/bettersandeep/lekha/pull/89), closed without a merge |
| 29 Nov, 15:13 | [#90](https://github.com/bettersandeep/lekha/issues/90) | A | 3 | 3 | `needs-human` | The review of the pull request still had an open finding at Medium or higher, and no fix round was left | [#91](https://github.com/bettersandeep/lekha/pull/91), merged |
| 29 Nov, 15:52 | [#92](https://github.com/bettersandeep/lekha/issues/92) | A | 1 | 1 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#93](https://github.com/bettersandeep/lekha/pull/93), merged |
| 29 Nov, 16:07 | [#63](https://github.com/bettersandeep/lekha/issues/63) | A | 1 | 1 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#94](https://github.com/bettersandeep/lekha/pull/94), merged |
| 29 Nov, 16:20 | [#79](https://github.com/bettersandeep/lekha/issues/79) | A | 2 | 2 | `needs-human` | The review before the commit still had an open finding at Medium or higher, and no fix round was left | [#96](https://github.com/bettersandeep/lekha/pull/96), merged |
| 29 Nov, 17:54 | [#79](https://github.com/bettersandeep/lekha/issues/79) | A | 3 | 3 | `needs-human` | The review before the commit still had an open finding at Medium or higher, and no fix round was left | [#96](https://github.com/bettersandeep/lekha/pull/96), merged |
| 29 Nov, 18:32 | [#95](https://github.com/bettersandeep/lekha/issues/95) | A | 2 | 1 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#97](https://github.com/bettersandeep/lekha/pull/97), merged |
| 29 Nov, 21:04 | [#64](https://github.com/bettersandeep/lekha/issues/64) | A | 2 | 2 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#98](https://github.com/bettersandeep/lekha/pull/98), merged |
| 29 Nov, 21:40 | [#101](https://github.com/bettersandeep/lekha/issues/101) | A | 2 | 1 | `needs-human` | The agent changed no file in a fix round: it agreed with a finding whose fix is outside the ticket, or it disputed the finding | [#104](https://github.com/bettersandeep/lekha/pull/104), merged |
| 29 Nov, 22:11 | [#102](https://github.com/bettersandeep/lekha/issues/102) | A | 3 | 3 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#105](https://github.com/bettersandeep/lekha/pull/105), merged |
| 29 Nov, 22:50 | [#103](https://github.com/bettersandeep/lekha/issues/103) | A | 2 | 2 | `ready-for-human` | CI green, and the Qodo review of the head is complete with nothing open at Medium or higher | [#106](https://github.com/bettersandeep/lekha/pull/106), merged |
| 30 Nov, 00:17 | [#109](https://github.com/bettersandeep/lekha/issues/109) | B | 3 | 3 | `needs-human` | The review of the pull request still had an open finding at Medium or higher, and no fix round was left | [#111](https://github.com/bettersandeep/lekha/pull/111), merged |

## How this file was made

- Each run writes a log, `run.log`, in the state folder of the runner on the owner's Mac. Its last line is the end state with the reason.
- A script read those lines, and took the pull request of each ticket and its state from GitHub.
- The reasons are grouped into the six kinds of the table above. The exact reason of each stop is the comment of the runner on the ticket.
- One more run is not in the table: it was stopped from outside, because `main` changed under it. Two runs were in progress when this file was made.
- Runs from before the first row have no log in this state folder and are not in the table.
