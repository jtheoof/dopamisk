#!/usr/bin/env python3
r"""Look for private names in what the commits since a base add.

The repository is public, and each commit of a branch lands as it is: a
name that a later commit takes out is still there for all to read. So this
looks through every commit's added lines, new file names and message.

It looks for the names in Dopamisk's own config, which is only on your
computer: characters, accounts, chat channels, the pilots in alerts and in
the fleet left out of scans, mining and intel sources and IDs; and for the path of your home folder. Not for
your corporation, alliance or systems, which the config doesn't name: make
sure of those yourself. Without a config there's nothing to look for, and
nothing is checked.

They're found as whole words, in any case, also written as one word, with
other separators or across two added lines ("Ana Prime" in ana_prime or
AnaPrimeTest). So as not to find what isn't a name:

- One of up to four characters is found as it's written in the config or
  all in capitals.
- A single word that the repository already has is left out, as it's
  likely an ordinary one ("Local").

What's found is never printed, as logs get around: only where it is, and
where in the config the name comes from, with *** for a folder or file that
has one in its name. Pictures, other binary files and text that isn't UTF-8
can't be read, so they're listed for you to look at.

Not looked at: what isn't committed, who the commits are by, letters written
as escapes (\u00e9), and a name of which only a part is on an added line.

Usage:
    scripts/private-names.py [<base>]    # origin/master by default

Exits with 0 if there's nothing, 1 if there is or it couldn't be checked,
and 3 with no names to look for. Only git and the Python standard library
(3.11 or later) are needed.
"""

import json
import os
import re
import subprocess
import sys
import tomllib
import unicodedata
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parent.parent
# EVE's own public data, which has every system and item in it.
LEFT_OUT = ":(exclude,glob)assets/eve/*.json"
NOTHING_TO_LOOK_FOR = 3
# Up to this long, a word is likely to be part of something else.
SHORT = 4
# EVE's shortest names, and the shortest number that can only be an ID.
SHORTEST = 3
SHORTEST_ID = 6
# What may stand between the words of a name: spaces and a few signs, such as
# the end of a line and the start of the next one's comment.
BETWEEN = r"(?:\s*(?:\\[nrt]|%[0-9A-Fa-f]{2}|&nbsp;|[^\w\s]|_)){0,8}\s*"
# Where a word starts. An underscore ends one, as in a function's name, and
# so do a capital after a small letter, and what stands for a character in a
# string ("\\n"), an address or a terminal's colours.
START = (
    r"(?:(?<![^\W_])|(?<=[a-z])(?=[A-Z])|(?<=\\[nrt])|(?<=%[0-9A-Fa-f]{2})"
    r"|(?<=\[\dm)|(?<=\[\d\dm))"
)
# Where it ends: not at the apostrophe of "haven't", but at that of "Ana's".
END = r"(?:(?![^\W_]|['’](?!s\b)[^\W_])|(?<=[a-z])(?=[A-Z]))"
END_OR_NUMBER = rf"(?:{END}|(?=\d))"


class Stop(Exception):
    """Why it can't be checked. Its text never has a name in it."""


class Word:
    def __init__(self, text, source):
        self.text = unicodedata.normalize("NFC", text)
        self.source = source

    def is_plain(self):
        """One word of letters, which could be in any dictionary."""
        return self.text.isalpha()

    def pattern(self):
        if self.text.isdecimal():
            return re.compile(r"(?<!\d)(?<!\d_)" + "_?".join(self.text) + r"(?!_?\d)")
        if len(self.text) <= SHORT:
            cases = dict.fromkeys((self.text, self.text.upper()))
            spelling = "|".join(spelled(c, r"[\s_-]+") for c in cases)
            return re.compile(f"{START}(?:{spelling}){END}")
        end = END if re.search(r"\d", self.text) else END_OR_NUMBER
        return re.compile(f"{START}(?i:{spelled(self.text, BETWEEN)}){end}")

    def hidden(self):
        """Wherever it could be read in a path, also as part of a word."""
        if self.text.isdecimal():
            return re.compile("_?".join(self.text))
        return re.compile(spelled(self.text, BETWEEN), re.IGNORECASE)


def spelled(text, between):
    # A hyphen is part of the name: "X-1" isn't "X1".
    signs = {"-": "[-_]", "'": "['’]?", "’": "['’]?"}
    return between.join("".join(signs.get(c) or re.escape(c) for c in w) for w in text.split())


def config_dir():
    if own := os.environ.get("DOPAMISK_CONFIG_DIR"):
        return Path(own)
    base = os.environ.get("XDG_CONFIG_HOME") or Path.home() / ".config"
    return Path(base) / "dopamisk"


def state_dir():
    base = os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state"
    return Path(base) / "dopamisk"


def read(path, parse):
    """What's in a file, or None if there's no such file. What a parser
    says of an error can quote the file, so it isn't passed on."""
    try:
        return parse(path.read_text(encoding="utf-8-sig"))
    except FileNotFoundError:
        return None
    except (OSError, ValueError):
        raise Stop(f"{path.name} can't be read") from None


def table(value):
    return value if isinstance(value, dict) else {}


def items(value):
    return value if isinstance(value, list) else []


def config_names():
    """The names in Dopamisk's own files, each with where it is."""
    folder = config_dir()
    found = []

    def add(where, *names):
        found.extend((name, where) for name in names)

    config = table(read(folder / "config.toml", tomllib.loads))
    add("config.toml: characters", *items(config.get("characters")))
    add("config.toml: main_character", config.get("main_character"))
    add("config.toml: route_characters", *items(config.get("route_characters")))
    add("config.toml: character_hotkeys", *table(config.get("character_hotkeys")))
    add("config.toml: sync.skip", *items(table(config.get("sync")).get("skip")))
    for scan in ("local_scan", "grid_scan"):
        add(f"config.toml: {scan}.regions", *table(table(config.get(scan)).get("regions")))
    add("config.toml: scanner.left_out", *items(table(config.get("scanner")).get("left_out")))
    fleet = state_dir() / "scanner-fleet.json"
    add("scanner-fleet.json", *items(read(fleet, json.loads)))
    for channel in items(table(config.get("intel")).get("channels")):
        add("config.toml: intel.channels", table(channel).get("name"))
    for rule in items(table(config.get("alerts")).get("rules")):
        when = table(table(rule).get("when"))
        near = table(when.get("near"))
        add("config.toml: alerts.rules", *items(when.get("pilots")), near.get("character"))
        add("config.toml: alerts.rules", *(when.get(k) for k in ("channel", "sender", "name")))
    for kind in ("mining", "intel"):
        for source in items(table(config.get(kind)).get("sources")):
            add(f"config.toml: {kind}.sources", table(source).get("name"))
            try:
                add(f"config.toml: {kind}.sources", urlsplit(table(source).get("address") or "").hostname)
            except ValueError:
                pass

    accounts = table(read(folder / "eve_accounts.toml", tomllib.loads))
    for account in map(table, items(accounts.get("account"))):
        names = items(account.get("characters"))
        add("eve_accounts.toml", account.get("name"), account.get("id"), *names)

    def named(value):
        for child in value.values() if isinstance(value, dict) else items(value):
            if isinstance(child, dict):
                add("characters.json", child.get("name"), child.get("id"))
            named(child)

    named([read(folder / "characters.json", json.loads)])

    positions = table(read(folder / "preview_positions.toml", tomllib.loads))
    add("preview_positions.toml", *table(positions.get("positions")))

    words = {}
    for name, where in found:
        # An ID says who it is as well as a name does.
        name = str(name).strip() if isinstance(name, (str, int)) else ""
        if len(name) >= (SHORTEST_ID if name.isdecimal() else SHORTEST):
            words.setdefault(name.casefold(), Word(name, where))
    return list(words.values())


def git(*args, stdin=None, fine=(0,)):
    # Names go to git on its standard input: anyone on the computer can
    # read a command line.
    # What's pushed is the commits themselves, not what replaces them here.
    command = ["git", "--no-replace-objects", "-c", "core.quotePath=false", *args]
    # It wins over -U0.
    env = {k: v for k, v in os.environ.items() if k != "GIT_DIFF_OPTS"}
    done = subprocess.run(command, cwd=ROOT, env=env, input=stdin, capture_output=True)
    if done.returncode not in fine:
        raise Stop(f"git {args[0]} failed")
    return done.stdout


def leave_out_ordinary(words, base):
    """The words but the single ones that the repository already has."""
    plain = [w for w in words if w.is_plain()]
    if not plain:
        return words
    asked = "\n".join(w.text for w in plain) + "\n"
    options = ("-h", "-o", "-w", "-i", "-I", "-F", "--no-color", "--no-line-number", "--no-column")
    out = git("grep", *options, "-f", "-", base, "--", ".", LEFT_OUT, stdin=asked.encode(), fine=(0, 1))
    there = unicodedata.normalize("NFC", out.decode(errors="replace")).split("\n")
    known = {w.casefold() for w in there}
    return [w for w in words if not (w.is_plain() and w.text.casefold() in known)]


class Added:
    """What the commits add: text, with the lines that follow each other
    together, names of files, and the files that can't be read."""

    def __init__(self, base):
        # (commit, path or None for its message, text, number of its first line)
        self.blocks = []
        # (commit, path)
        self.names = []
        self.unread = []
        self.commits = 0
        if git("rev-list", "--min-parents=3", f"{base}..HEAD"):
            raise Stop("git doesn't show what a merge of three branches or more adds")
        self.messages(base)
        self.patches(base)

    def messages(self, base):
        log = git("log", "-z", "--no-show-signature", "--encoding=UTF-8", "--format=%h%n%B", f"{base}..HEAD")
        for entry in log.decode(errors="replace").split("\0"):
            commit, _, message = entry.partition("\n")
            if commit:
                self.commits += 1
                self.blocks.append((commit, None, message, 1))

    def patches(self, base):
        # Every option that the user's git config could change is given.
        log = git(
            "log", "-p", "-U0", "--inter-hunk-context=0", "--full-history", "--remerge-diff",
            "--find-renames", "--no-color", "--no-ext-diff", "--no-textconv",
            "--no-show-signature", "--submodule=short", "--ignore-submodules=none",
            "--src-prefix=a/", "--dst-prefix=b/", "--format=%x00%h",
            f"{base}..HEAD", "--", ".", LEFT_OUT,
        )  # fmt: skip
        commit = path = None
        removed = added = 0
        for raw in log.split(b"\n"):
            line = raw.decode(errors="replace")
            # Inside a hunk a line can look like anything: it's told by how
            # many the hunk said there would be.
            if removed and line.startswith("-"):
                removed -= 1
            elif added and line.startswith("+"):
                added -= 1
                block.append(line[1:])
                if "\ufffd" in line:
                    self.unread.append((commit, path))
                if not added:
                    self.blocks.append((commit, path, "\n".join(block), first))
            elif line.startswith("\\"):
                pass
            elif removed or added:
                raise Stop("git's answer isn't understood")
            elif line.startswith("\0"):
                commit = line[1:]
            elif line.startswith("diff --git "):
                # The same path twice, unless it's renamed: see below.
                both = line[len("diff --git ") :]
                path = both[len(both) // 2 + 1 :].strip('"').removeprefix("b/")
            elif line.startswith("new file mode "):
                self.name(commit, path)
            elif line.startswith(("rename to ", "copy to ")):
                path = line.split(" to ", 1)[1].strip('"')
                self.name(commit, path)
            elif line.startswith("Binary files ") and not line.endswith(" and /dev/null differ"):
                self.unread.append((commit, path))
            elif hunk := re.match(r"@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@", line):
                removed, first, added = (int(n) if n else 1 for n in hunk.groups())
                block = []
        if removed or added:
            raise Stop("git's answer isn't understood")

    def name(self, commit, path):
        self.names.append((commit, path))
        if "\ufffd" in path:
            self.unread.append((commit, path))


def look(words, added):
    patterns = [(w, w.pattern()) for w in words]
    # The folder of whoever commits says who they are, too.
    home = Path.home()
    if len(home.parts) > 2:
        patterns.append((None, re.compile(re.escape(str(home)) + r"(?![\w-])")))

    hidden = [w.hidden() for w in words]
    hidden += [p for w, p in patterns if not w]

    def masked(path):
        parts = path.split("/")
        for pattern in hidden:
            for match in pattern.finditer(path):
                first, last = (path.count("/", 0, at) for at in match.span())
                parts[first : last + 1] = ["***"] * (last + 1 - first)
        return "/".join(parts)

    def source(word):
        return word.source if word else "the path of your home folder"

    found = {}
    for commit, path in added.names:
        text = unicodedata.normalize("NFC", path)
        for word, pattern in patterns:
            if pattern.search(text):
                found[f"{commit} {masked(text)}: in the file's name ({source(word)})"] = None
    for commit, path, text, first in added.blocks:
        where = masked(unicodedata.normalize("NFC", path)) if path else "commit message"
        text = unicodedata.normalize("NFC", text)
        for word, pattern in patterns:
            for match in pattern.finditer(text):
                line = first + text.count("\n", 0, match.start())
                found[f"{commit} {where}:{line} ({source(word)})"] = None
    unread = dict.fromkeys(f"{c} {masked(unicodedata.normalize('NFC', p))}" for c, p in added.unread)
    return list(found), list(unread)


def main():
    base = sys.argv[1] if len(sys.argv) > 1 else "origin/master"
    names = config_names()
    if not names:
        print("no names in Dopamisk's config to look for")
        return NOTHING_TO_LOOK_FOR

    if base.startswith("-"):
        raise Stop("the base isn't a commit")
    git("rev-parse", "--verify", "--quiet", f"{base}^{{commit}}")
    words = leave_out_ordinary(names, base)
    added = Added(base)
    found, unread = look(words, added)

    summary = f"commits: {added.commits}, names from Dopamisk's config: {len(words)}"
    if left := len(names) - len(words):
        summary += f", {left} too common left out"
    print(summary)
    if git("status", "--porcelain"):
        print("What isn't committed yet wasn't looked at.")
    if found:
        print("Found, by commit, file and line (and where in the config the name is):")
        print(*(f"  {f}" for f in found), sep="\n")
        print("Change the commits themselves: one on top leaves it in the history.")
    if unread:
        print("Can't be read: look at it yourself for names and places:")
        print(*(f"  {p}" for p in unread), sep="\n")
    return 1 if found else 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Stop as e:
        print(f"couldn't look: {e}")
        sys.exit(1)
    except (Exception, KeyboardInterrupt) as e:
        # A traceback could quote a name.
        at = e.__traceback__
        while at.tb_next:
            at = at.tb_next
        print(f"couldn't look: {type(e).__name__} at {Path(__file__).name}:{at.tb_lineno}")
        sys.exit(1)
