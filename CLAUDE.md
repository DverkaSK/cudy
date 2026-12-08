# Agent notes

- Read `.specify/memory/constitution.md` first. It overrides everything else here.
- `baseline/*.xml` is the source of truth. Feature specs under `specs/` cite it as
  `file.xml#ID` and update it in the same change when a decision moves.
- Run `python tools/validate.py` after editing any baseline file. The schema is `baseline/spec.xsd`.
- Never commit real secrets. Use placeholders like `YOUR_SECRET`.
- Repository text is English.
