"""Check every baseline/*.xml file against baseline/spec.xsd.

Usage: python tools/validate.py
Needs lxml (pip install lxml). Exits non-zero if any file fails.
"""

import sys
from pathlib import Path

from lxml import etree

ROOT = Path(__file__).resolve().parent.parent
BASELINE = ROOT / "baseline"


def reference_errors(doc) -> list[str]:
    """libxml2 does not check xs:IDREF(S) targets, so do it here."""
    errors = []
    ids = {}
    for el in doc.iter():
        if not isinstance(el.tag, str) or el.tag == "spec":
            continue
        ident = el.get("id")
        if ident is None:
            continue
        if ident in ids:
            errors.append(f"line {el.sourceline}: duplicate id '{ident}' (first on line {ids[ident]})")
        ids.setdefault(ident, el.sourceline)
    for el in doc.iter():
        if not isinstance(el.tag, str):
            continue
        for attr in ("sources", "depends"):
            for ref in (el.get(attr) or "").split():
                if ref not in ids:
                    errors.append(f"line {el.sourceline}: {attr}='{ref}' points to no id in this file")
    return errors


def main() -> int:
    schema = etree.XMLSchema(etree.parse(str(BASELINE / "spec.xsd")))
    failed = 0
    for path in sorted(BASELINE.glob("*.xml")):
        doc = etree.parse(str(path))
        errors = []
        if not schema.validate(doc):
            errors += [f"line {e.line}: {e.message}" for e in schema.error_log]
        errors += reference_errors(doc)
        if errors:
            failed += 1
            print(f"FAIL  {path.name}")
            for err in errors:
                print(f"      {err}")
        else:
            print(f"ok    {path.name}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
