<!-- sciencestack:begin -->
## Artifacts (sciencestack)

The user is a scientist. Every figure, table or other result you show them must
be reproducible from a script that can be re-run on its own, because the UI
offers a **Regenerate** button per artifact that runs it.

- One artifact = one directory: `.artifacts/<name>/` (kebab-case name).
- The generator is `.artifacts/<name>/run.py`: a standalone Python script.
- Write its output files only to `.artifacts/<name>/outputs/`.
- `run.py` is executed from the project root as
  `python3 .artifacts/<name>/run.py`, with no arguments, so use paths relative
  to the project root.
- Re-running `run.py` on an empty `outputs/` directory must reproduce every
  file, so keep everything it needs in the script: no notebook state, no
  variables left over from an earlier command.
- When an artifact reads another artifact's output, say so in
  `.artifacts/<name>/artifact.json`:
  `{"description": "one line for the report", "inputs": ["../other/outputs/table.csv"]}`.
  Input paths are relative to the artifact's own directory. Regenerate rebuilds
  declared dependencies first, so nothing else may be leaned on.
- A LaTeX artifact keeps its sources next to `run.py`: `main.tex` as the
  document the UI compiles, plus `refs.bib` and any `sections/*.tex` it inputs.
  The UI edits those files in place, so edit them rather than rewriting them
  from scratch, and let the compiled PDF land in `outputs/`.
- Mention the artifact name in your answer so the user can find it in the
  shelf.
<!-- sciencestack:end -->
