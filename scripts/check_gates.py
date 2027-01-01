"""Validate screen and transaction evidence without trusting ledger summaries."""

import argparse
import json
import re
import tomllib
from collections import Counter
from pathlib import Path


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


class Verdict:
    def __init__(self, *, allow_unverified_native=False):
        self.allow_unverified_native = allow_unverified_native
        self.exempt_native = []
        self.failures = []
        self.unverified = []
        self.counts = Counter(screens=0, entries=0, verified_transactions=0)

    def report(self):
        return {
            "passed": not self.failures and not self.unverified,
            "failures": self.failures,
            "unverified": self.unverified + self.exempt_native,
            "counts": self.counts,
        }

    def missing(self, reason):
        self.unverified.append(reason)
        self.failures.append(reason)

    def screens(self, data):
        commit = data.get("commit")
        if not label(commit) or not re.fullmatch("[a-fA-F0-9]{4,64}", commit):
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
        for src, name in [(row, "roi_min_ssim"), (roi, "min_ssim"), (roi, "worst_ssim")]:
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

    def logic(self, data, tests):
        groups = [data[k] for k in ("entries", "rules", "items") if k in data]
        if len(groups) != 1 or not isinstance(groups[0], list) or not groups[0]:
            self.missing("expected one non-empty entries, rules or items list")
            return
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
            if tier in (
                "corpus_decode",
                "static_layout",
                "helper_unit",
                "transaction_diff",
                "stub",
                "unverified",
            ):
                self.counts[tier] += 1
            else:
                self.counts["unknown_tier"] += 1
            if status not in ("VERIFIED", "ORACLE_VERIFIED"):
                if tier not in ("corpus_decode", "static_layout", "helper_unit") or status not in (
                    "PASS",
                    "PASSED",
                    "CHECKED",
                ):
                    self.missing(f"{key}: unverified (status={status}, tier={tier})")
                continue
            problems = []
            if tier != "transaction_diff":
                problems.append(f"evidence_tier={tier}")
            if not label(row.get("fixture")):
                problems.append("fixture")
            test = row.get("rust_test")
            if not label(test) or test not in tests:
                problems.append(f"unknown rust_test={test}")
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
    print(f"Passed {cases} gate cases")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--screen-ledger", type=Path)
    parser.add_argument("--logic-ledger", type=Path)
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
    verdict = Verdict(allow_unverified_native=args.allow_unverified_native)
    for path, kind in [(args.screen_ledger, "screen"), (args.logic_ledger, "logic")]:
        if path is None:
            continue
        if args.json_report and args.json_report.resolve() == path.resolve():
            parser.error("report would overwrite input")
        try:
            data = json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=unique_fields)
            if not isinstance(data, dict):
                verdict.missing(f"{path}: expected a JSON object")
                continue
            if kind == "logic":
                verdict.logic(data, rust_tests(Path(__file__).resolve().parents[1]))
            else:
                verdict.screens(data)
        except (OSError, ValueError, RecursionError) as error:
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
