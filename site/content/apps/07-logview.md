---
title: Log viewer
summary: Opens large log files and searches them in background jobs.
---

It shows the first lines at once while the rest is indexed, follows a growing file, searches with matches arriving as they are found, and filters by level, time and text. Only the lines on screen are kept in memory.

![A log with highlighted search matches, a histogram of lines over time and a filtered view of errors below](../img/app-logview.png)

The source is in [apps/logview](https://github.com/xmonader/cutelang/tree/master/apps/logview). Its README says how to build, run and test it, and what it leaves out.
