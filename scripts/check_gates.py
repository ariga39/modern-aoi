"""Validate screen and transaction evidence without trusting ledger summaries."""

import argparse
import json
import re
import tomllib
import xml.etree.ElementTree as ET
from collections import Counter
from pathlib import Path

if __package__:
    from .aoi_ssim import NAME, SETTINGS
else:
    from aoi_ssim import NAME, SETTINGS


def label(value):
    return isinstance(value, str) and bool(value.strip())


def count(value):
    return type(value) is int and value >= 0


def score(value):
    return type(value) in (int, float) and -1 <= value <= 1


def unique_fields(pairs):
    result = {}
    for key, value in pairs:
        if key in result:
            raise ValueError(f"duplicate field {key}")
        result[key] = value
    return result


def rust_tests(root):
    """Index ordinary #[test] functions by crate and source module."""

    def manifest(folder):
        return tomllib.loads((folder / "Cargo.toml").read_text(encoding="utf8"))

    def sources(folder, crate):
        src = folder / "src"
        for path in src.rglob("*.rs"):
            parts = list(path.relative_to(src).with_suffix("").parts)
            if parts[-1] in ("lib", "main", "mod"):
                parts.pop()
            yield path, [crate, *parts]

        # Each integration target is its own crate, rooted at tests/name.rs
        # or tests/name/main.rs. Keep nested modules under that target.
        integration = folder / "tests"
        for path in integration.rglob("*.rs"):
            parts = list(path.relative_to(integration).with_suffix("").parts)
            if len(parts) > 1 and parts[-1] in ("main", "mod"):
                parts.pop()
            parts[0] = parts[0].replace("-", "_")
            yield path, parts

    function = re.compile(r"\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+(\w+)\s*\(")
    tests = set()
    for member in manifest(root)["workspace"]["members"]:
        folder = root / member
        crate = manifest(folder)["package"]["name"].replace("-", "_")
        for path, parts in sources(folder, crate):
            modules = []
            pending = False
            for line in path.read_text(encoding="utf8").splitlines():
                indent = len(line) - len(line.lstrip())
                if line.strip() == "}" and modules and modules[-1][0] == indent:
                    modules.pop()
                if match := re.match(r"\s*(?:pub\S*\s+)?mod (\w+) \{", line):
                    modules.append((indent, match[1]))
                if line.strip() == "#[test]":
                    pending = True
                elif line.strip() and not line.lstrip().startswith(("#", "//")):
                    if pending and (match := function.match(line)):
                        tests.add("::".join([*parts, *(m for _, m in modules), match[1]]))
                    pending = False
    return tests


NARROW_SCOPES = ("static_dispatch", "name_mapping", "unit_helper", "replay_equivalence")
SCOPES = (*NARROW_SCOPES, "transaction_diff")
NARROW_TIERS = ("corpus_decode", "static_layout", "helper_unit", *NARROW_SCOPES)
REVISION_KEYS = ("commit", "revision", "git_sha")


def read_json(path):
    return json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=unique_fields)


def valid_revision(value):
    return label(value) and re.fullmatch("[a-fA-F0-9]{4,64}", value) is not None


def revision_of(data, source):
    values = [data[k] for k in REVISION_KEYS if k in data]
    if not values or not valid_revision(values[0]) or any(v != values[0] for v in values):
        raise ValueError(f"missing, invalid or conflicting {source} revision")
    return values[0]


def canonical(binary, name):
    # Nextest qualifies integration targets with their package name.
    binary = binary.rsplit("::", 1)[-1].rsplit("/", 1)[-1]
    return binary.replace("-", "_") + "::" + name


def nextest_tests(data, revision):
    if (
        not isinstance(data, dict)
        or "rust-suites" not in data
        or not isinstance(data["rust-suites"], dict)
    ):
        raise ValueError("expected nextest rust-suites")
    if revision_of(data, "nextest") != revision:
        raise ValueError("stale nextest revision")
    tests = set()
    for binary, suite in data["rust-suites"].items():
        if (
            not label(binary)
            or not isinstance(suite, dict)
            or not isinstance(suite.get("testcases"), dict)
        ):
            raise ValueError("invalid nextest suite")
        if suite.get("status", "listed") != "listed":
            continue
        for name, case in suite["testcases"].items():
            if not label(name) or not isinstance(case, dict):
                raise ValueError("invalid nextest testcase")
            match = case.get("filter-match", {"status": "matches"})
            if (
                case.get("ignored", False) is False
                and isinstance(match, dict)
                and match.get("status") == "matches"
            ):
                tests.add(canonical(binary, name))
    return tests


def cargo_tests(output, identities=None):
    """Use Cargo headers for identity, or filter independently identified tests."""
    header = re.compile(r"Running .+ \((?:.*[/\\])?([\w-]+)-[0-9a-fA-F]{16}(?:\.exe)?\)")
    names = Counter()
    binary = None
    has_headers = False
    for line in output.splitlines():
        line = line.strip()
        if line.startswith("Running "):
            match = header.fullmatch(line)
            if not match or (not has_headers and names):
                raise ValueError("invalid or incomplete Cargo Running headers")
            binary = match[1]
            has_headers = True
        elif line.startswith("Doc-tests "):
            binary = None
        elif line.endswith(": test"):
            name = line.removesuffix(": test")
            if binary:
                names[canonical(binary, name)] += 1
            elif not has_headers:
                names[name] += 1
    unique = {name for name, n in names.items() if n == 1}
    if has_headers:
        return unique if identities is None else unique & identities
    if identities is None:
        raise ValueError("headerless --cargo-test-list requires --nextest-list or --junit")
    return {test for test in identities if test.partition("::")[2] in unique}


def junit_tests(root, revision):
    """Index passing executions, retaining failures even if another result passed."""
    passed, rejected = set(), {}
    revisions = set()
    for node in root.iter():
        for key in REVISION_KEYS:
            if key in node.attrib:
                revisions.add(node.get(key))
            if node.tag == "property" and node.get("name") == key:
                revisions.add(node.get("value", node.text))
    if not valid_revision(revision) or revisions != {revision}:
        raise ValueError("missing or stale JUnit revision")
    for suite in root.iter("testsuite"):
        for case in suite.findall("testcase"):
            name = case.get("name")
            if not label(name):
                raise ValueError("missing JUnit test name")
            binary = case.get("classname") or suite.get("name")
            key = canonical(binary, name) if binary else name
            reason = next(
                (
                    child.tag
                    for child in case
                    if child.tag in ("failure", "error", "skipped", "filtered")
                ),
                None,
            )
            for attr in ("status", "result"):
                value = case.get(attr, "passed").lower()
                if value not in ("run", "passed", "pass", "success", "completed"):
                    reason = value
            if reason is not None:
                rejected[key] = f"JUnit {reason}"
            else:
                passed.add(key)
    return passed - rejected.keys(), rejected


def compiled_tests(args, data):
    if not (args.cargo_test_list or args.nextest_list or args.junit):
        return rust_tests(Path(__file__).resolve().parents[1]), {}
    tests = None
    rejected = {}
    if args.nextest_list or args.junit:
        revision = revision_of(data, "logic ledger")
    if args.nextest_list:
        tests = nextest_tests(read_json(args.nextest_list), revision)
    if args.junit:
        passed, rejected = junit_tests(ET.parse(args.junit).getroot(), revision)
        tests = passed if tests is None else tests & passed
    if args.cargo_test_list:
        tests = cargo_tests(args.cargo_test_list.read_text(encoding="utf-8-sig"), tests)
    return tests, rejected


def valid_metric(block):
    if not isinstance(block, dict) or block.get("name") != NAME or not label(block.get("version")):
        return False
    settings = block.get("settings")
    return settings == SETTINGS and all(type(settings[k]) is type(v) for k, v in SETTINGS.items())


class Verdict:
    def __init__(self, *, allow_unverified_native=False):
        self.allow_unverified_native = allow_unverified_native
        self.exempt_native = []
        self.coverage = []
        self.failures = []
        self.unverified = []
        self.counts = Counter(screens=0, entries=0, verified_transactions=0)

    def report(self):
        return {
            "passed": not self.failures and not self.unverified,
            "failures": self.failures,
            "unverified": self.unverified + self.exempt_native,
            "counts": self.counts,
            "campaigns": self.coverage,
        }

    def missing(self, reason):
        self.unverified.append(reason)
        self.failures.append(reason)

    def inventory(self, data, kind, seen, expected):
        sources = [data[k] for k in ("expected_inventory", "manifest") if k in data]
        if expected is not None:
            sources.append(expected)
        keys = (
            ("screens", "required_screens")
            if kind == "screen"
            else ("rules", "entries", "logic", "items")
        )
        inventories = []
        for source in sources:
            if isinstance(source, dict):
                source = source.get("expected_inventory", source)
            if isinstance(source, dict):
                inventories.extend([source[k] for k in keys if k in source] or [None])
            else:
                inventories.append(source)
        for source in inventories:
            if isinstance(source, dict):
                source = list(source)
            if not isinstance(source, list) or not source:
                self.missing(f"invalid expected {kind} inventory")
                continue
            ids = set()
            for item in source:
                key = item.get("id") if isinstance(item, dict) else item
                if not label(key) or key in ids:
                    self.missing(f"invalid or duplicate expected {kind} {key}")
                    continue
                ids.add(key)
                if key not in seen:
                    self.missing(f"missing expected {kind} {key}")

    def campaigns(self, campaigns):
        if isinstance(campaigns, dict):
            campaigns = (
                [campaigns]
                if "generated" in campaigns
                else [
                    dict(row, id=name) if isinstance(row, dict) else row
                    for name, row in campaigns.items()
                ]
            )
        if not isinstance(campaigns, list) or not campaigns:
            self.missing("invalid campaigns")
            return
        fields = ("generated", "accepted", "rejected", "completed", "cold_restarts")
        for index, row in enumerate(campaigns):
            if not isinstance(row, dict) or not all(count(row.get(k)) for k in fields):
                self.missing(f"campaign {index}: invalid counters")
                continue
            key = row.get("id", index)
            if (
                row["accepted"] + row["rejected"] != row["generated"]
                or row["completed"] > row["accepted"]
            ):
                self.missing(f"campaign {key}: inconsistent counters")
            transitions = row.get("required_transitions")
            if not isinstance(transitions, dict):
                self.missing(f"campaign {key}: invalid required_transitions")
                continue
            self.coverage.append(
                {
                    "id": key,
                    **{k: row[k] for k in fields},
                    "required_transitions": transitions,
                }
            )
            for name, hits in transitions.items():
                if not label(name) or not count(hits) or hits == 0:
                    self.missing(f"campaign {key}: required transition {name} count={hits}")

    def screens(self, data, expected=None):
        if "metric" in data and not valid_metric(data["metric"]):
            self.missing("invalid metric")
        commit = data.get("commit")
        if not valid_revision(commit):
            self.missing("missing or invalid commit SHA")
        rows = data.get("screens")
        if isinstance(rows, list):
            rows = [
                (r.get("id", r.get("key", r.get("name"))), r) if isinstance(r, dict) else (None, r)
                for r in rows
            ]
        else:
            rows = list(rows.items()) if isinstance(rows, dict) else []
        if not rows:
            self.missing("expected non-empty screens")
        seen = set()
        for index, (key, row) in enumerate(rows):
            self.counts["screens"] += 1
            if not label(key) or key in seen or not isinstance(row, dict):
                self.missing(f"screen {index}: invalid or duplicate entry {key}")
                continue
            seen.add(key)
            before = len(self.failures)
            self.screen(key, row, data)
            if len(self.failures) > before:
                self.counts["failed_screens"] += 1
        self.inventory(data, "screen", seen, expected)
        required = data.get("required_screens")
        if not isinstance(required, list) or not required:
            self.missing("expected non-empty required_screens list")
        else:
            for key in required:
                if not label(key) or key not in seen:
                    self.missing(f"missing required screen {key}")
        self.mutations(data.get("negative_mutation_selftest"))

    def screen(self, key, row, data):
        def field(source, *names):
            values = [source[n] for n in names if n in source]
            if len(values) > 1:
                self.failures.append(f"{key}: duplicate metrics {names}")
            return values[0] if values else None

        def required(name):
            flags = [obj.get(name, False) for obj in (data, row)]
            if any(type(flag) is not bool for flag in flags):
                self.failures.append(f"{key}: invalid {name}")
            return any(flags)

        def metric(name, value, minimum):
            if not score(value):
                self.missing(f"{key}: missing or invalid {name} ({value})")
            elif value < minimum:
                self.failures.append(f"{key}: {name} {value} < {minimum}")

        if row.get("unverified", False) is not False or row.get("status") in (
            "UNVERIFIED",
            "FAILED",
            "unverified",
            "failed",
        ):
            self.missing(f"{key}: screen marked failed or unverified")
        kind = row.get("classification", "static")
        if kind not in ("static", "dynamic"):
            self.failures.append(f"{key}: invalid classification")
        threshold = 0.90 if kind == "dynamic" else 0.95
        metric(
            "primary SSIM",
            field(row, "gl_vs_py_ssim", "ssim", "gate2a_gl_vs_py_agf_ssim"),
            threshold,
        )
        oracle = field(row, "gl_vs_oracle_ssim", "gate2a_gl_vs_unicorn_oracle_ssim")
        native = field(row, "native_ref_1x", "gate2b_native_ref_1x")
        verified = native is True or str(native).upper() == "VERIFIED"
        if "metric" in row and not valid_metric(row["metric"]):
            self.missing(f"{key}: invalid metric")
        if "metric" in row and "metric" in data and row["metric"] != data["metric"]:
            self.missing(f"{key}: conflicting metric")
        columns = ("gate2a", "oracle", "native")
        sources = row.get("evidence_sources", {})
        if not isinstance(sources, dict) or set(sources) - set(columns):
            self.missing(f"{key}: invalid evidence_sources")
        elif "evidence_sources" in row or any(f"{c}_source" in row for c in columns):
            seen = set()
            for column in columns:
                attr = f"{column}_source"
                source = row.get(attr, sources.get(column))
                if (
                    column == "native"
                    and not verified
                    and attr not in row
                    and column not in sources
                ):
                    continue
                if not label(source) or (attr in row and column in sources):
                    self.missing(f"{key}: missing or ambiguous {attr}")
                elif source.strip() in seen:
                    self.missing(f"{key}: reused evidence source for {column}")
                else:
                    seen.add(source.strip())
        needs_native = required("require_native_ref") or not self.allow_unverified_native
        if not verified:
            reason = f"{key}: native_ref_1x unverified ({native})"
            if needs_native:
                self.missing(reason)
            else:
                self.exempt_native.append(reason)
        metric("oracle SSIM", oracle, threshold)
        if score(oracle) and oracle >= threshold:
            self.counts["oracle_passed"] += 1
        if required("require_2x") and field(row, "has_2x", "gl_2x_present") is not True:
            self.missing(f"{key}: missing 2x")
        for names in [
            ("unauthorized_nodes", "u", "gate1_unauth"),
            ("ink_bad", "ink", "gate3_ink_bad"),
        ]:
            value = field(row, *names)
            if not count(value):
                self.missing(f"{key}: missing or invalid {names[0]}")
            elif value:
                self.failures.append(f"{key}: {names[0]}={value}")

        roi = field(row, "roi", "gate2a_gl_vs_py_roi")
        if roi is None and "roi" not in row and "gate2a_gl_vs_py_roi" not in row:
            roi = {}
        if not isinstance(roi, dict):
            self.missing(f"{key}: invalid ROI evidence")
            return
        checked = [src[n] for src, n in [(row, "roi_checked_count"), (roi, "checked")] if n in src]
        if not checked or not all(count(n) and n > 0 and n == checked[0] for n in checked):
            self.missing(f"{key}: no valid ROI checked count")
        failed = [
            src[n] for src, n in [(row, "roi_failed_count"), (roi, "failed_count")] if n in src
        ]
        for name in ("failed_rois", "failed"):
            if name in roi:
                items = roi[name]
                if isinstance(items, list):
                    failed.append(len(items))
                    for item in items:
                        self.failures.append(f"{key}: failed ROI {item}")
                else:
                    failed.append(items)
        if not failed or not all(count(n) for n in failed):
            self.missing(f"{key}: missing or invalid ROI failure count")
        elif any(failed):
            self.counts["failed_rois"] += max(failed)
            self.failures.append(f"{key}: {max(failed)} failed ROIs")
        for src, name in [
            (row, "roi_min_ssim"),
            (roi, "min_ssim"),
            (roi, "worst_ssim"),
        ]:
            if name in src:
                metric("ROI minimum SSIM", src[name], 0.90)

    def mutations(self, obj):
        if not isinstance(obj, dict) or not obj:
            self.missing("missing negative_mutation_selftest")
            return
        erase = obj.get("erase_control", obj.get("erase", obj))
        shift = obj.get("shift_1px", obj.get("shift", obj))
        if not isinstance(erase, dict) or not isinstance(shift, dict):
            self.missing("invalid mutation evidence")
            return
        caught = erase.get("caught", erase.get("erase_80x30_roi_caught"))
        baseline = erase.get("baseline_failed_on_target")
        if not (count(caught) and count(baseline) and caught > baseline):
            self.missing(f"erase: no proven new failure (caught={caught}, baseline={baseline})")
        orig = shift.get("orig_ssim", shift.get("shift_1px_orig_ssim"))
        mut = shift.get("mut_ssim", shift.get("shift_1px_mut_ssim"))
        hits = shift.get("shift_roi_caught", shift.get("roi_caught"))
        if not ((score(orig) and score(mut) and mut < orig) or (count(hits) and hits > 0)):
            self.missing("shift_1px: no SSIM drop or ROI detection")

    def logic(self, data, tests, expected=None, rejected=None):
        if "campaigns" in data:
            self.campaigns(data["campaigns"])
        groups = [data[k] for k in ("entries", "rules", "items") if k in data]
        if len(groups) != 1 or not isinstance(groups[0], list) or not groups[0]:
            self.missing("expected one non-empty entries, rules or items list")
            groups = [[]]
        seen = set()
        for index, row in enumerate(groups[0]):
            self.counts["entries"] += 1
            if not isinstance(row, dict) or not label(row.get("id")) or row["id"] in seen:
                self.missing(f"entry {index}: invalid or duplicate id")
                continue
            key = row["id"]
            seen.add(key)
            tier = row.get("evidence_tier")
            status = row.get("status")
            scope = row.get("comparison_scope")
            if "comparison_scope" in row:
                if scope not in SCOPES:
                    self.missing(f"{key}: invalid comparison_scope={scope}")
                else:
                    self.counts[f"scope_{scope}"] += 1
            if tier in (*NARROW_TIERS, "transaction_diff", "stub", "unverified"):
                self.counts[tier] += 1
            else:
                self.counts["unknown_tier"] += 1
            test = row.get("rust_test")
            test_problem = None
            if not label(test) or test not in tests:
                reason = (rejected or {}).get(test, "unknown") if label(test) else "invalid"
                test_problem = f"{reason} rust_test={test}"
            if status not in ("VERIFIED", "ORACLE_VERIFIED"):
                if "rust_test" in row and test_problem:
                    self.missing(f"{key}: {test_problem}")
                if tier not in NARROW_TIERS or status not in ("PASS", "PASSED", "CHECKED"):
                    self.missing(f"{key}: unverified (status={status}, tier={tier})")
                continue
            problems = []
            if scope != "transaction_diff":
                problems.append(f"comparison_scope={scope}")
            if tier != "transaction_diff":
                problems.append(f"evidence_tier={tier}")
            if not label(row.get("fixture")):
                problems.append("fixture")
            if test_problem:
                problems.append(test_problem)
            if row.get("state_diff_checked") is not True:
                problems.append("state_diff_checked")
            if type(row.get("uses_prng", True)) is not bool:
                problems.append("invalid uses_prng")
            if row.get("uses_prng") is not False and row.get("prng_draws_checked") is not True:
                problems.append("prng_draws_checked")
            if problems:
                self.missing(f"{key}: unverified_claim: {', '.join(problems)}")
            else:
                self.counts["verified_transactions"] += 1
        self.inventory(data, "rule", seen, expected)


def self_test():
    test = "sample::tests::round_trip"
    screen = {
        "ssim": 0.95,
        "native_ref_1x": "VERIFIED",
        "gl_vs_oracle_ssim": 0.95,
        "roi_checked_count": 2,
        "roi_failed_count": 0,
        "u": 0,
        "ink": 0,
    }
    mutation = {"caught": 1, "baseline_failed_on_target": 0, "orig_ssim": 0.99, "mut_ssim": 0.98}
    screens = {
        "commit": "abc1234",
        "screens": {"panel": screen},
        "required_screens": ["panel"],
        "negative_mutation_selftest": mutation,
    }
    rule = {
        "id": "move",
        "status": "ORACLE_VERIFIED",
        "evidence_tier": "transaction_diff",
        "comparison_scope": "transaction_diff",
        "fixture": "steps",
        "rust_test": test,
        "state_diff_checked": True,
        "prng_draws_checked": True,
    }
    cases = 0

    def check(expected, visual=None, logic=None, *, allow_unverified_native=False):
        nonlocal cases
        verdict = Verdict(allow_unverified_native=allow_unverified_native)
        if visual is not None:
            verdict.screens(visual)
        if logic is not None:
            verdict.logic(logic, {test})
        cases += 1
        if verdict.report()["passed"] != expected:
            raise AssertionError((visual, logic, verdict.report()))
        return verdict.report()

    check(True, screens, {"entries": [rule]})
    check(False, {k: v for k, v in screens.items() if k != "required_screens"})
    no_native = dict(screen, native_ref_1x=None, require_native_ref=False)
    limited = dict(screens, screens={"panel": no_native}, require_native_ref=False)
    check(False, limited)
    report = check(True, limited, allow_unverified_native=True)
    if report["unverified"] != ["panel: native_ref_1x unverified (None)"]:
        raise AssertionError(report)
    for changes in [{"gl_vs_oracle_ssim": None}, {"gl_vs_oracle_ssim": 0.94}, {"ssim": None}]:
        check(
            False,
            dict(limited, screens={"panel": dict(no_native, **changes)}),
            allow_unverified_native=True,
        )
    check(False, dict(limited, required_screens=[]), allow_unverified_native=True)
    for allow in (False, True):
        verdict = Verdict(allow_unverified_native=allow)
        verdict.unverified.append("unresolved evidence")
        if verdict.report()["passed"]:
            raise AssertionError(verdict.report())
        cases += 1
    flat = {
        "gate2a_gl_vs_py_agf_ssim": 0.99,
        "gate2a_gl_vs_unicorn_oracle_ssim": 0.97,
        "gate2b_native_ref_1x": True,
        "gate1_unauth": 0,
        "gate3_ink_bad": 0,
        "gate2a_gl_vs_py_roi": {"checked": 1, "worst_ssim": 0.95, "failed": []},
    }
    check(True, dict(screens, screens={"panel": flat}))
    flat["gate2a_gl_vs_py_roi"]["failed"].append("button")
    check(False, dict(screens, screens={"panel": flat}))
    check(False, dict(screens, screens=[dict(screen, id="panel")] * 2))
    check(False, logic={"entries": [rule, rule]})
    check(
        True,
        dict(
            screens,
            screens=[
                {
                    "id": "panel",
                    "classification": "dynamic",
                    "gl_vs_py_ssim": 0.90,
                    "roi": {"checked": 1, "failed_rois": []},
                    "unauthorized_nodes": 0,
                    "ink_bad": 0,
                    "native_ref_1x": True,
                    "gl_vs_oracle_ssim": 0.90,
                    "has_2x": True,
                }
            ],
            require_native_ref=True,
            require_2x=True,
        ),
    )
    check(
        True,
        dict(
            screens,
            negative_mutation_selftest={
                "erase_control": {"caught": 2, "baseline_failed_on_target": 1},
                "shift_1px": {"shift_roi_caught": 1},
            },
        ),
    )
    for changes in [
        {"commit": ""},
        {"screens": {}},
        {"required_screens": ["absent"]},
        {"required_screens": []},
        {"require_2x": True},
        {"negative_mutation_selftest": {}},
    ]:
        check(False, dict(screens, **changes))
    for changes in [
        {"unverified": True},
        {"ssim": 0.99, "roi_failed_count": 1},
        {"ssim": 0.94},
        {"ssim": None},
        {"ssim": float("nan")},
        {"ssim": True},
        {"ssim": float("inf")},
        {"ssim": 0.89, "classification": "dynamic"},
        {"classification": "unknown"},
        {"roi_min_ssim": 0.89},
        {"roi_checked_count": 0},
        {"roi_failed_count": -1},
        {"roi": {"failed_rois": ["button"]}},
        {"u": 1},
        {"ink": 1},
        {"gl_vs_oracle_ssim": 0.94},
        {"native_ref_1x": None},
        {"gl_vs_oracle_ssim": None},
        {"require_2x": True, "has_2x": False},
    ]:
        check(False, dict(screens, screens={"panel": dict(screen, **changes)}))
    for name in screen:
        partial = screen.copy()
        del partial[name]
        check(False, dict(screens, screens={"panel": partial}))
    for changes in [
        {"baseline_failed_on_target": 1},
        {"baseline_failed_on_target": None},
        {"caught": 0},
        {"mut_ssim": 0.99},
        {"orig_ssim": None},
    ]:
        check(False, dict(screens, negative_mutation_selftest=dict(mutation, **changes)))
    check(True, logic={"rules": [dict(rule, uses_prng=False, prng_draws_checked=False)]})
    check(True, logic={"items": [{"id": "unit", "status": "PASS", "evidence_tier": "helper_unit"}]})
    check(False, logic={"entries": []})
    check(False, logic={"entries": [{"id": "old", "status": "ORACLE_VERIFIED"}], "verified": 1})
    for changes in [
        {"evidence_tier": "stub"},
        {"evidence_tier": "unverified"},
        {"evidence_tier": "helper_unit"},
        {"status": "FAILED"},
        {"id": ""},
        {"fixture": " "},
        {"rust_test": "sample::tests"},
        {"rust_test": "old::round_trip"},
        {"state_diff_checked": 1},
        {"prng_draws_checked": False},
        {"uses_prng": 0},
    ]:
        check(False, logic={"entries": [dict(rule, **changes)]})

    check(False, dict(screens, expected_inventory=["panel", "absent"]))
    check(False, logic={"entries": [rule], "manifest": {"rules": ["move", "absent"]}})
    check(True, dict(screens, manifest={"screens": ["panel"]}))
    check(True, logic={"entries": [rule], "expected_inventory": ["move"]})
    verdict = Verdict()
    verdict.screens(screens, ["hidden"])
    verdict.logic({"entries": [rule]}, {test}, ["hidden"])
    if verdict.failures != [
        "missing expected screen hidden",
        "missing expected rule hidden",
    ]:
        raise AssertionError(verdict.report())
    cases += 1

    sources = {"gate2a": "primary", "oracle": "oracle", "native": "native"}
    metadata = {"name": NAME, "version": "1.0", "settings": SETTINGS}
    for passed, extra in [
        (True, {"evidence_sources": sources, "metric": metadata}),
        (False, {"evidence_sources": dict(sources, native="primary")}),
        (False, {"gate2a_source": "x", "oracle_source": "y", "native_source": "x"}),
        (False, {"evidence_sources": sources, "native_source": "duplicate"}),
        (False, {"metric": dict(metadata, version="")}),
        (False, {"metric": dict(metadata, name="other")}),
        (
            False,
            {"metric": dict(metadata, settings=dict(SETTINGS, gaussian_weights=1))},
        ),
    ]:
        check(passed, dict(screens, screens={"panel": dict(screen, **extra)}))
    try:
        json.loads('{"metric":{"version":"1","version":"2"}}', object_pairs_hook=unique_fields)
    except ValueError:
        cases += 1
    else:
        raise AssertionError("duplicate field accepted")

    for scope in SCOPES:
        scoped = dict(rule, comparison_scope=scope)
        full = scope == "transaction_diff"
        for status in ("VERIFIED", "ORACLE_VERIFIED"):
            report = check(full, logic={"entries": [dict(scoped, status=status)]})
            if report["counts"]["verified_transactions"] != int(full):
                raise AssertionError(report)
        if not full:
            narrow = dict(scoped, status="PASS", evidence_tier="helper_unit")
            report = check(True, logic={"entries": [narrow]})
            if report["counts"][f"scope_{scope}"] != 1 or report["counts"]["verified_transactions"]:
                raise AssertionError(report)
    check(False, logic={"entries": [dict(rule, comparison_scope=None)]})
    for status in ("VERIFIED", "ORACLE_VERIFIED"):
        missing_scope = dict(rule, status=status)
        del missing_scope["comparison_scope"]
        report = check(False, logic={"entries": [missing_scope]})
        if report["counts"]["verified_transactions"]:
            raise AssertionError(report)
    check(True, logic={"entries": [rule], "manifest": {"items": ["move"]}})
    check(False, logic={"entries": [rule], "manifest": {"items": ["absent"]}})
    campaign = {
        "generated": 4,
        "accepted": 3,
        "completed": 3,
        "rejected": 1,
        "cold_restarts": 2,
    }
    for hits in (0, 1, False, -1):
        item = dict(campaign, required_transitions={"advance": hits})
        report = check(hits == 1, logic={"entries": [rule], "campaigns": [item]})
        if report["campaigns"][0]["required_transitions"]["advance"] != hits:
            raise AssertionError(report)

    def evidence(expected, tests, rejected=None):
        nonlocal cases
        verdict = Verdict()
        verdict.logic({"entries": [rule]}, tests, rejected=rejected)
        if verdict.report()["passed"] != expected:
            raise AssertionError(verdict.report())
        cases += 1

    def invalid(function, *args):
        nonlocal cases
        try:
            function(*args)
        except ValueError:
            cases += 1
        else:
            raise AssertionError(f"{function.__name__} accepted invalid evidence")

    header = "Running unittests src/lib.rs (target/debug/deps/sample-0123456789abcdef.exe)\n"
    bare = "tests::round_trip: test\n"
    evidence(True, cargo_tests(header + bare + "other: benchmark"))
    evidence(False, cargo_tests(header + "tests::round_trip: benchmark"))
    evidence(False, cargo_tests(header + bare + bare))
    invalid(cargo_tests, bare)
    invalid(cargo_tests, f"{test}: test")
    invalid(cargo_tests, header.replace("0123456789abcdef", "bad") + bare)
    evidence(True, cargo_tests(bare, {test}))
    evidence(False, cargo_tests("tests::other: test", {test}))
    other = header.replace("sample-", "other-") + bare
    evidence(False, cargo_tests(other, {test}))
    evidence(True, cargo_tests(other + header + bare))
    integration = (
        "Running tests/check-one.rs (target\\debug\\deps\\check-one-0123456789abcdef)\n"
        + bare
    )
    revision = "abc1234"
    suite = {"testcases": {"tests::round_trip": {"ignored": False}}}
    listing = {"rust-suites": {"sample::check-one": suite}, "git_sha": revision}
    xml = ET.fromstring(
        '<testsuite name="sample::check-one"><properties>'
        '<property name="revision" value="abc1234"/></properties>'
        '<testcase name="tests::round_trip"/></testsuite>'
    )
    for ids in (
        cargo_tests(integration),
        nextest_tests(listing, revision),
        junit_tests(xml, revision)[0],
    ):
        if ids != {"check_one::tests::round_trip"}:
            raise AssertionError(ids)
        cases += 1
    for data in ({}, {"commit": "invalid"}, {"commit": revision, "git_sha": "def1234"}):
        invalid(revision_of, data, "logic ledger")
    invalid(nextest_tests, {"rust-suites": {}}, revision)
    invalid(nextest_tests, listing, "def1234")
    for case in (
        {"ignored": False},
        {"ignored": True},
        {"filter-match": {"status": "mismatch"}},
    ):
        suite = {"testcases": {"tests::round_trip": case}}
        evidence(
            case == {"ignored": False},
            nextest_tests({"rust-suites": {"sample": suite}, "commit": revision}, revision),
        )
    for child in ("", "<error/>", "<failure/>", "<skipped/>", "<filtered/>"):
        xml = ET.fromstring(
            f'<testsuite name="sample" commit="abc1234">'
            f'<testcase name="tests::round_trip">{child}</testcase></testsuite>'
        )
        evidence(not child, *junit_tests(xml, "abc1234"))
    evidence(False, *junit_tests(ET.fromstring('<testsuite commit="abc1234"/>'), revision))
    invalid(junit_tests, ET.fromstring("<testsuite/>"), revision)
    invalid(junit_tests, xml, "def1234")
    print(f"Passed {cases} gate cases")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--screen-ledger", type=Path)
    parser.add_argument("--logic-ledger", type=Path)
    parser.add_argument("--expected-screens", type=Path, help="Independent JSON list of screen IDs")
    parser.add_argument("--expected-logic", type=Path, help="Independent JSON list of rule IDs")
    parser.add_argument(
        "--nextest-list",
        type=Path,
        help="Nextest JSON with a top-level commit, revision or git_sha "
        "matching the required ledger revision",
    )
    parser.add_argument(
        "--cargo-test-list",
        type=Path,
        help="Capture cargo test -- --list 2>&1 with Running headers. "
        "Bare names require --nextest-list or --junit",
    )
    parser.add_argument(
        "--junit",
        type=Path,
        help="Require passing tests and an XML commit, revision or git_sha "
        "attribute or property matching the required ledger revision",
    )
    parser.add_argument("--json-report", type=Path)
    parser.add_argument(
        "--allow-unverified-native",
        action="store_true",
        help="Allow unverified native references for Gate 2A only. Oracle SSIM is still required.",
    )
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    if args.self_test:
        self_test()
    elif not (args.screen_ledger or args.logic_ledger):
        parser.error("provide a ledger or --self-test")
    if args.expected_screens and not args.screen_ledger:
        parser.error("--expected-screens requires --screen-ledger")
    if (
        args.expected_logic or args.nextest_list or args.cargo_test_list or args.junit
    ) and not args.logic_ledger:
        parser.error("logic evidence requires --logic-ledger")
    for name, path in vars(args).items():
        if (
            isinstance(path, Path)
            and name != "json_report"
            and args.json_report
            and args.json_report.resolve() == path.resolve()
        ):
            parser.error("report would overwrite input")
    verdict = Verdict(allow_unverified_native=args.allow_unverified_native)
    for path, kind in [(args.screen_ledger, "screen"), (args.logic_ledger, "logic")]:
        if path is None:
            continue
        try:
            manifest = args.expected_logic if kind == "logic" else args.expected_screens
            expected = read_json(manifest) if manifest else None
            if manifest and expected is None:
                raise ValueError("null expected inventory")
            data = read_json(path)
            if not isinstance(data, dict):
                verdict.missing(f"{path}: expected a JSON object")
                continue
            if kind == "logic":
                tests, rejected = compiled_tests(args, data)
                verdict.logic(data, tests, expected, rejected)
            else:
                verdict.screens(data, expected)
        except (OSError, ValueError, ET.ParseError, RecursionError) as error:
            verdict.missing(f"{path}: {error}")
    report = verdict.report()
    output = json.dumps(report, indent=2)
    if args.json_report:
        args.json_report.write_text(output + "\n", encoding="utf8", newline="\n")
    if args.screen_ledger or args.logic_ledger:
        print(output)
    return int(not report["passed"])


if __name__ == "__main__":
    raise SystemExit(main())
