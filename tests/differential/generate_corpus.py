#!/usr/bin/env python3
"""Deterministically generate the append-only HMAC-SHA256-v3 differential corpus.

The output is *input* for kolo.net/tools/Kolo.Oracle, not expected hashes. The
oracle materialises real C# JournalEntry/JournalLine objects and appends
`expected_hash_hex` to produce corpus.jsonl. This script never computes a hash
and never touches corpus.jsonl.

Default output: tests/differential/corpus.input.jsonl (10,240 cases).

    python3 tests/differential/generate_corpus.py
    python3 tests/differential/generate_corpus.py --cases 64 /tmp/smoke.jsonl
"""

from __future__ import annotations

import argparse
import hashlib
import json
import random
from decimal import Decimal
from pathlib import Path

CASE_COUNT = 10_240
SEED = 20261203
PROFILE_COUNT = 16

# Fixed 32-byte fixture key, never a production key. Same value in every case.
FIXTURE_KEY_ASCII = "kolo-v3-fixed-key-0123456789abcd"
assert len(FIXTURE_KEY_ASCII.encode("utf-8")) == 32
KEY_HEX = FIXTURE_KEY_ASCII.encode("utf-8").hex()
assert len(KEY_HEX) == 64

SIGNATURE_VERSION = "HMAC-SHA256-v3"
ORG_ID = "00000000-0000-0000-0000-000000000001"
BOOKS = [
    "0190f1c3-0000-7000-8000-000000000001",
    "0190f1c3-0000-7000-8000-000000000002",
    "0190f1c3-0000-7000-8000-000000000003",
    "0190f1c3-0000-7000-8000-000000000004",
]

CURRENCIES = ["NGN", "USD", "EUR", "GBP", "KES", "ZAR", "GHS", "XOF"]
KEY_IDS = [
    None,
    "key-1",
    "key-2",
    "key-3",
    "key-4",
    "key-5",
    "key-6",
    "key-7",
    "key-rotated-2026",
    "key-α",
]

# Unicode, emoji, XML-significant characters, quotes and arithmetic operators.
SPECIAL_TEXTS = [
    "café & <x> 😀",
    "a+b'c",
    'he said "hi" & left <tag>',
    "Ω ≈ 𝔘nicode — £100",
    "<script>alert('x')</script> & 日本語",
]

# (version nibble, variant nibble) pairs. Same prefix and node make these GUIDs
# differ *only* in the version/variant nibbles.
GUID_NIBBLES = [(1, 8), (4, 8), (5, 8), (7, 8), (7, 9), (7, 10), (7, 11), (6, 8)]

F8_TIE_VALUES = ["0.000000005", "0.000000015", "1.234567845", "1.234567855", "2.000000005"]
EIGHT_DP_VALUES = ["10.00000000", "10.00000001", "123456789.12345678", "0.00000010", "1.23000000"]


def guid(version: int, variant: int, node: int, prefix: str = "0190f1c2") -> str:
    """Canonical lowercase .NET Guid.ToString() shape with explicit nibbles."""
    return f"{prefix}-0000-{version:x}000-{variant:x}000-{node:012x}"


def money(value: str, places: int = 8) -> str:
    """All money values are decimal strings, never JSON numbers."""
    return f"{Decimal(value):.{places}f}"


def timestamp(rnd: random.Random, *, microsecond_only: bool = False,
              nonzero_tick: bool = False) -> str:
    """A .NET 'O' string with exactly seven fractional digits and a Z suffix.

    microsecond_only forces the 100 ns tick digit to zero (PostgreSQL round trip).
    nonzero_tick forces it non-zero (full .NET tick precision).
    """
    if microsecond_only:
        fraction = rnd.randrange(0, 1_000_000) * 10
    elif nonzero_tick:
        fraction = rnd.randrange(1_000_000, 10_000_000)
    else:
        fraction = rnd.randrange(10_000_000)
    return (
        f"2026-{rnd.randint(1, 12):02d}-{rnd.randint(1, 28):02d}"
        f"T{rnd.randint(0, 23):02d}:{rnd.randint(0, 59):02d}:{rnd.randint(0, 59):02d}"
        f".{fraction:07d}Z"
    )


def raw_json_string(value: str) -> str:
    return json.dumps({"k": value}, ensure_ascii=False, separators=(",", ":"))


def make_line(
    rnd: random.Random,
    index: int,
    *,
    account_id: str,
    amount: str,
    is_debit: bool,
    balance_before: str,
    balance_after: str,
    description: str | None = None,
    created_by_user_id: str | None = None,
    metadata_json: str | None = None,
    currency: str | None = None,
    line_id: str | None = None,
) -> dict:
    return {
        "id": line_id or guid(7, 8, 0x1000 + index),
        "account_id": account_id,
        "amount": amount,
        "is_debit": is_debit,
        "currency": currency or rnd.choice(CURRENCIES),
        "balance_before": balance_before,
        "balance_after": balance_after,
        "description": description,
        "created_by_user_id": created_by_user_id,
        "metadata_json": metadata_json,
    }


def previous_hash(sequence_number: int) -> str:
    if sequence_number == 1:
        return "GENESIS"
    return hashlib.sha256(f"fixture-chain-{sequence_number - 1}".encode()).hexdigest()


def build_case(index: int, rnd: random.Random) -> dict:
    """Build one input case. `index` is 1-based and equals the sequence number."""
    profile = (index - 1) % PROFILE_COUNT
    special = SPECIAL_TEXTS[(index - 1) % len(SPECIAL_TEXTS)]

    entry = {
        "sequence_number": index,
        "reference": f"REF-{index:05d}",
        "description": f"Differential v3 case {index:05d}",
        "previous_hash": previous_hash(index),
        "source": "API",
        "signature_version": SIGNATURE_VERSION,
        "organisation_id": ORG_ID,
        "book_id": BOOKS[(index - 1) % len(BOOKS)],
        "key_id": "key-1",
        "created_by_user_id": f"u-{index % 7 + 1}",
        "created_by_user_name": "User One",
        "approved_by_user_id": None,
        "approved_at": None,
        "reversed_entry_id": None,
        "reversal_reason": None,
        "correlation_id": None,
        "request_ip": None,
        "user_agent": None,
        "entry_date": timestamp(rnd),
        "created_at": timestamp(rnd),
        "metadata": {"note": "café & <x> 😀", "tag": f"t-{index:05d}"},
        "lines": [
            make_line(
                rnd, 0,
                account_id=guid(7, 8, 0x00A1),
                amount=money("12.34567890"),
                is_debit=True,
                balance_before=money("0.00000000"),
                balance_after=money("12.34567890"),
            ),
            make_line(
                rnd, 1,
                account_id=guid(7, 8, 0x00B1),
                amount=money("12.34567890"),
                is_debit=False,
                balance_before=money("0.00000000"),
                balance_after=money("-12.34567890"),
            ),
        ],
    }

    # Broad randomized nullability, except where a profile pins the shape.
    if profile not in (0, 1):
        nullable = [
            "organisation_id", "key_id", "created_by_user_name", "approved_by_user_id",
            "approved_at", "reversed_entry_id", "reversal_reason", "correlation_id",
            "request_ip", "user_agent", "metadata",
        ]
        for field in nullable:
            if rnd.random() < 0.35:
                entry[field] = None
        for line in entry["lines"]:
            for field in ("description", "created_by_user_id", "metadata_json"):
                if rnd.random() < 0.4:
                    line[field] = None

    # Profile 0: every nullable field null; all nullable line fields null.
    if profile == 0:
        for field in (
            "organisation_id", "key_id", "created_by_user_name", "approved_by_user_id",
            "approved_at", "reversed_entry_id", "reversal_reason", "correlation_id",
            "request_ip", "user_agent", "metadata",
        ):
            entry[field] = None
        for line in entry["lines"]:
            line["description"] = None
            line["created_by_user_id"] = None
            line["metadata_json"] = None

    # Profile 1: every nullable field non-null, timestamps truncated to microseconds.
    if profile == 1:
        entry["organisation_id"] = ORG_ID
        entry["key_id"] = "key-2"
        entry["created_by_user_name"] = "User One — approver contact 😀"
        entry["approved_by_user_id"] = "approver-1"
        entry["approved_at"] = timestamp(rnd, microsecond_only=True)
        entry["reversed_entry_id"] = guid(7, 8, 0x0123)
        entry["reversal_reason"] = "Amendment with café & <x> 😀"
        entry["correlation_id"] = f"corr-{index:05d}"
        entry["request_ip"] = "192.168.1.10"
        entry["user_agent"] = "Mozilla/5.0 (compatible; KoloOracle/1.0; 😀)"
        entry["entry_date"] = timestamp(rnd, microsecond_only=True)
        entry["created_at"] = timestamp(rnd, microsecond_only=True)
        entry["metadata"] = {"note": "fully populated", "tag": "a+b'c"}
        for line in entry["lines"]:
            line["description"] = "line fully populated"
            line["created_by_user_id"] = "u-line-1"
            line["metadata_json"] = raw_json_string("line metadata 😀")

    # Profiles 2 and 3: bool True/False ordering, both input orders.
    if profile in (2, 3):
        account = guid(7, 8, 0x0202)
        amount = money(f"{index % 100}.12345678")
        debit = make_line(
            rnd, 0, account_id=account, amount=amount, is_debit=True,
            balance_before=money("100.00000000"), balance_after=money("100.12345678"),
            description="debit",
        )
        credit = make_line(
            rnd, 1, account_id=account, amount=amount, is_debit=False,
            balance_before=money("100.00000000"), balance_after=money("99.87654322"),
            description="credit",
        )
        entry["lines"] = [debit, credit] if profile == 2 else [credit, debit]

    # Profiles 4 and 5: identical sort keys except Id; BalanceAfter and
    # Description differ but are not part of the v3 sort key.
    if profile in (4, 5):
        account = guid(7, 8, 0x0404)
        ids = [guid(7, 8, 0x0411), guid(7, 8, 0x0412), guid(7, 8, 0x0413)]
        tied = [
            make_line(
                rnd, j, account_id=account, amount=money("1.00000000"), is_debit=True,
                balance_before=money("0.00000000"), balance_after=money(f"{j + 1}.00000000"),
                description=f"tie-{j}", line_id=line_id,
            )
            for j, line_id in enumerate(ids)
        ]
        entry["lines"] = tied if profile == 4 else list(reversed(tied))

    # Profiles 6 and 7: GUIDs that differ only in version/variant nibbles.
    if profile in (6, 7):
        entry["book_id"] = guid(
            GUID_NIBBLES[index % len(GUID_NIBBLES)][0],
            GUID_NIBBLES[index % len(GUID_NIBBLES)][1],
            0x0003,
        )
        lines = []
        for j, (version, variant) in enumerate(GUID_NIBBLES):
            lines.append(make_line(
                rnd, j,
                account_id=guid(version, variant, 0x0099),
                amount=money(f"{j + 1}.00000001"),
                is_debit=(j % 2 == 0),
                balance_before=money(f"{j}.00000000"),
                balance_after=money(f"{j + 1}.00000001"),
                line_id=guid(version, variant, 0x0077 + j),
            ))
        entry["lines"] = lines if profile == 6 else list(reversed(lines))

    # Profile 8: F8 midpoint ties and 9-decimal inputs that .NET rounds to 8dp.
    if profile == 8:
        offset = (index - 1) % len(F8_TIE_VALUES)
        first = F8_TIE_VALUES[offset]
        second = F8_TIE_VALUES[(offset + 1) % len(F8_TIE_VALUES)]
        entry["lines"] = [
            make_line(
                rnd, 0, account_id=guid(7, 8, 0x0801), amount=first, is_debit=True,
                balance_before="0.000000005", balance_after="3.141592655",
            ),
            make_line(
                rnd, 1, account_id=guid(7, 8, 0x0802), amount=second, is_debit=False,
                balance_before="3.141592655", balance_after="0.000000005",
            ),
        ]

    # Profile 9: exact 8dp values, trailing zeros and large magnitudes.
    if profile == 9:
        offset = (index - 1) % len(EIGHT_DP_VALUES)
        entry["lines"] = [
            make_line(
                rnd, 0, account_id=guid(7, 8, 0x0901), amount=EIGHT_DP_VALUES[offset],
                is_debit=True, balance_before=money("0.00000000"),
                balance_after=EIGHT_DP_VALUES[(offset + 1) % len(EIGHT_DP_VALUES)],
            ),
            make_line(
                rnd, 1, account_id=guid(7, 8, 0x0902), amount=EIGHT_DP_VALUES[(offset + 2) % len(EIGHT_DP_VALUES)],
                is_debit=False, balance_before=money("1000.00000000"),
                balance_after=money("999.00000000"),
            ),
        ]

    # Profile 10: negative balances on both sides of the posting.
    if profile == 10:
        entry["lines"] = [
            make_line(
                rnd, 0, account_id=guid(7, 8, 0x0A01), amount=money("12.34567890"),
                is_debit=True, balance_before=money("-100.00000000"),
                balance_after=money("-87.65432110"),
            ),
            make_line(
                rnd, 1, account_id=guid(7, 8, 0x0A02), amount=money("12.34567890"),
                is_debit=False, balance_before=money("-0.00000001"),
                balance_after=money("-12.34567891"),
            ),
        ]

    # Profile 11: reversal entries with target id and reason.
    if profile == 11:
        entry["source"] = "reversal"
        entry["reversed_entry_id"] = guid(7, 8, 0x0B00 + (index % 1000))
        entry["reversal_reason"] = f"Correction — {special}"
        entry["approved_by_user_id"] = "approver-reversal"
        entry["approved_at"] = timestamp(rnd, microsecond_only=True)

    # Profile 12: multiple books inside the same tenant/organisation, with an
    # empty metadata map (which renders as "" in the preimage, like null).
    if profile == 12:
        entry["organisation_id"] = ORG_ID
        entry["book_id"] = BOOKS[(index // PROFILE_COUNT) % len(BOOKS)]
        entry["metadata"] = {}

    # Profile 13: unicode / emoji / < > & + ' in every free-text slot.
    if profile == 13:
        entry["description"] = f"{special} — description {index}"
        entry["created_by_user_name"] = f"User {special}"
        entry["metadata"] = {
            "note": special,
            "tag": "a+b'c",
            "quote": 'he said "hi" & left <x> 😀',
        }
        for line in entry["lines"]:
            line["description"] = special
            line["metadata_json"] = raw_json_string(special)

    # Profile 14: seven fractional digits, including non-zero 100 ns ticks.
    if profile == 14:
        entry["entry_date"] = timestamp(rnd, nonzero_tick=True)
        entry["created_at"] = timestamp(rnd, nonzero_tick=True)
        entry["approved_at"] = timestamp(rnd, nonzero_tick=True)
        entry["approved_by_user_id"] = "approver-14"

    # Profile 15: different key ids, including null and a unicode key id.
    if profile == 15:
        entry["key_id"] = KEY_IDS[(index // PROFILE_COUNT) % len(KEY_IDS)]

    # Zero lines are not valid postings. Never emit such a case.
    if not entry["lines"]:
        raise AssertionError(f"case {index} has no lines; skipping is mandatory")

    for line in entry["lines"]:
        assert isinstance(line["amount"], str) and isinstance(line["balance_before"], str)
        assert isinstance(line["balance_after"], str)
    for value in (entry["metadata"] or {}).values():
        assert isinstance(value, str), "metadata values must be JSON strings"

    return {
        "name": f"case-{index:05d}",
        "key_hex": KEY_HEX,
        "entry": entry,
    }


def generate(output: Path, cases: int, seed: int) -> None:
    rnd = random.Random(seed)
    output.parent.mkdir(parents=True, exist_ok=True)
    with output.open("w", encoding="utf-8", newline="\n") as handle:
        for index in range(1, cases + 1):
            case = build_case(index, rnd)
            handle.write(json.dumps(case, ensure_ascii=False, separators=(",", ":")))
            handle.write("\n")
    print(f"wrote {cases} cases to {output} (seed={seed}, key_hex={KEY_HEX})")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "output", nargs="?", type=Path,
        default=Path(__file__).with_name("corpus.input.jsonl"),
        help="output JSONL path (default: tests/differential/corpus.input.jsonl)",
    )
    parser.add_argument("--cases", type=int, default=CASE_COUNT)
    parser.add_argument("--seed", type=int, default=SEED)
    args = parser.parse_args()
    if args.cases < 1:
        parser.error("--cases must be >= 1")
    generate(args.output, args.cases, args.seed)


if __name__ == "__main__":
    main()
