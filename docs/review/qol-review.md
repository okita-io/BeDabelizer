# BeDabelizer: quality-of-life and UI flow review

Reviewed 2026-12-10 against `main` at `6de1b16` (engine and Flutter app built from that commit; the running window reports "BeDabelizer 0.1.0"). Window 1100x720, dark theme, macOS, retina captures. Example art: `~/git_repos/PuzzleExample/source-art/source-monsters/` (read-only; the owner's stack `2-ReFraming.bdstack` was loaded). Nothing in the repo was changed except these review files.

Screenshots are in `screenshots/` next to this file. Every task below cites one. "(inferred)" marks anything I did not see in the running app.

## Summary

The app is already coherent: the stack list, the Compare view and the checkerboard with selection overlay work and read clearly. What stops it feeling premium is mostly small stuff:

- The top toolbar mixes text links with unlabeled icons.
- Internal operation ids leak into the UI.
- The preview area changes size and clips when the path header wraps or when you zoom.
- Several controls have no tooltip, no error state, or hide the reason they are disabled.
- Dialogs lack a visible way out.

The list below is ordered by area. P1 means it hurts every session, P2 is a visible roughness, P3 is polish. S is under half a day, M is one to two days, L is more.

## How this was reviewed (and the limits)

I drove a build of current `main` (copy of the installed bundle with `App.framework` and the bridge dylib replaced, ad-hoc signed, launched with `BEDABELIZER_CONTROL=1`). Clicks went through the computer-use tool and window captures through `screencapture -l`. Images and stacks were loaded through the control socket, because the native file dialogs cannot be driven from here.

Exercised and seen:

- Empty state.
- Loading the owner's stack and a monster image.
- Selecting lines, and the up/down arrows.
- The options dialog for Extend canvas.
- The Add operation dialog.
- Settings.
- Compare with its Before/After pickers.
- Fill alpha, and the checkerboard with the selection overlay on a transparent result.
- The zoom control and Fit.
- Point marker display.
- Create layer behind.
- Dry run through the control CLI.

Not exercised, and why:

- **Native dialogs** (Open image/stack, Save stack, Save image, Input/Output folder). They did not respond to the tool.
- **Run with confirmation, the Run button, and Subfolders.** Run needs an input folder, which can only be chosen through the native dialog.
- **Browsing with arrow keys.** This needs a folder loaded in the app.
- **Dragging the Point marker and box handles.** My drag did not move the point (stack still read `[20,20]`; `screenshots/14-point-dragged.png`). I cannot tell whether that is the app or the tool's synthetic drag, so I make no claim.
- **Eyedropper, set color plus override.** Only the dialog layout was seen (`05`), not the pick.
- **Keyboard shortcuts.** Unverified (typing worked, with a delay of about a second before it painted).
- **Window resize and minimum size.**
- **Light theme.** The app only showed dark.
- **Error states** other than a disabled Run. The control-socket open of an `.mp4` returned `E_DECODE` to the CLI, but no in-app error was displayed because the app was not asked through its own UI.

## Tasks

### A. Toolbar and first run

1. **Make the empty states actionable.** Add an "Add operation" button in the stack's empty state and "Open image" in the preview's empty state. Both currently show only plain text ("Add an operation to start." and "Open, drop or paste an image…"). Seen in `01-empty-state.png`. P2, S.
2. **Unify the toolbar.** "Open image / Open stack / Save stack / New" are cyan text links, while undo, redo, clipboard and settings are icons. The clipboard icon has no label (paste image? copy?). Group them with spacing or dividers, use icons plus labels consistently, and add tooltips with shortcut hints. Seen in `01-empty-state.png`. P2, S.
3. **Show why Run is disabled where the button is.** The only reason ("Run processes a folder: choose an input folder…") is a small line at the very bottom of the window; the Run button itself is a near-invisible grey pill. Add a tooltip or an inline hint on Run, and raise the disabled contrast slightly. Seen in `02-stack-loaded-goblin.png`. P2, S.
4. **Fix the two-line "Input folder" / "Output folder" pills.** The labels wrap inside rounded pills and look cramped. Use a folder icon plus a short label, or widen the pills. Seen in `01-empty-state.png` and `02-stack-loaded-goblin.png`. P2, S.
5. **Move "Allow agents to control this app".** It sits between the stack and the Dry run / Save image / Run controls, so a security setting is next to run actions. Move it to Settings, or reduce it to a small status chip. Seen in `02-stack-loaded-goblin.png`. P3, S.

### B. Preview area

6. **Keep the header on one line.** A long image path wraps to two lines and the caption ("…1024x1024 from 1024x1024") wraps with it. This pushes the toolbar row and the picture down. Use a middle ellipsis on one line, with the full path in a tooltip. Compare `02-stack-loaded-goblin.png` (single line) with `12-transparent-checkerboard.png` (wrapped). P1, S.
7. **Keep the zoom stable while you click around.** Selecting different lines changed the zoom for the same image (39% in `12-transparent-checkerboard.png`, 30% in `13-point-selected-marker.png`), so the picture jumps in size. Also, "Show selection" appears and disappears with the line, which shifts the toolbar. Keep a fixed-size toolbar row and preserve the user's zoom. P2, M.
8. **Make zoom and Fit predictable.**
   - "Fit" only appears after zooming (`15-zoomed-in.png`).
   - At 50% and 66% the picture is clipped at the bottom with no scrollbars or indicator of where you are (`15-zoomed-in.png`, `16-after-move-up.png`).
   - The zoom control covers the picture's lower right corner.
   - Always show Fit (and a 100% shortcut), add scroll indicators, and consider a click on the percentage to reset.

   P2, M.
9. **Tidy the Compare header.** The Before and After pickers have different widths and their value text starts at different x positions. The picture starts lower and its bottom is cut off at the viewport edge. "Last line (7)" is unclear: is it the last line's output? Seen in `07-compare.png`. Align the two pickers, and say "After: output of line 7 (Save)". P2, S.
10. **Clarify what a selected line previews.** With the stack from `2-ReFraming.bdstack`, the Save line selected shows the picture at its original framing (`02-stack-loaded-goblin.png`), while Compare's After ("Last line (7)") shows the extended and resized result (`07-compare.png`). I could not tell which is the output of the Save line. Add a caption such as "Preview: output of line 7" or "input to line 7". P2, S.
11. **Soften the Show selection overlay.** On a transparent result the selection tint paints the whole checkerboard pink, which hides the transparency you are checking (`12-transparent-checkerboard.png`). Use a lower opacity, an outline, or marching ants on the selection edge. P2, M.
12. **Label the Fill alpha swatch.** Turning Fill alpha on makes an unlabeled white square appear next to the button; the toggled state is only a subtle background change. Add a "Backdrop" label or tooltip and a clearer on state. Seen in `10-fill-alpha.png`. P3, S.

### C. Stack list

13. **Make truncated summaries readable.** Row subtitles are cut with an ellipsis ("met…", "co…", "ba…") and there is no way to see the rest short of opening the options dialog. Add a tooltip, or wrap to two lines on selection. Seen in `02-stack-loaded-goblin.png`, `16-after-move-up.png`. P2, S.
14. **Hide internal ids from users.** Rows show raw ids and parameters such as "point from Point · color_at_input", "create_folders true, if_exists overwrite, met…", and the Add dialog shows "Geometry · auto_orient", "resize_px". Show friendly text ("Uses the color from line 1") and keep ids for agents. Seen in `02-stack-loaded-goblin.png`, `06-add-operation-menu.png`. P2, S.
15. **Make row controls larger and labelled.** The up, down and options icons are about 12 px with no tooltip. The options icon (sliders) is not obviously "edit". Add tooltips and a bigger hit area, and consider double-click on a row to open options (inferred: not tested). Seen in `02-stack-loaded-goblin.png`. P2, S.
16. **Explain the colored category icons.** Rows use teal, blue, orange and green glyphs with no legend; the same icons in the Add dialog are unlabeled filter chips. Add tooltips or captions to the chips. Seen in `06-add-operation-menu.png`. P2, S.

### D. Dialogs

17. **Add operation: give it a way out and more orientation.**
    - There is no visible Cancel or close button, and no hint that Esc or clicking outside works (clicking outside worked for me).
    - The list shows seven rows of 228 operations with no count.
    - Add a close button, a result count, and Recent/Favorites at the top.

    Autofocus on Search is good. Seen in `06-add-operation-menu.png`. P2, M.
18. **Options dialog polish.** Extend canvas lists Left, Right, Top, Bottom (an unusual order: top/right/bottom/left or left/top/right/bottom is expected). Values have no "px" unit. There is no Reset to default and no "link all sides". The helper text "Using the color from Color from coordinate (point) (line 2)" is accurate but repeats the name. Seen in `05-options-extend-canvas.png`. Whether the preview updates live while the dialog is open was not tested. P2, S.
19. **Settings: scroll cue and Escape.** The dialog is taller than the window and the content is cut mid-row (BiRefNet Lite) with no scrollbar visible. The GPU operation chips look like buttons but are display-only. The dialog has only "Done". Sending Escape did not close it in my test, checked about a minute apart and again later (`03-settings-dialog.png`); this may be the tool's key delivery, so treat it as unconfirmed. P2, S.

### E. Path fields and feedback

20. **Show validation on the Image path field.** I typed one character into the middle of the path. The field then read `…/goblin-xaxe.png` while the caption still said `goblin-axe.png` and the preview was unchanged, with no error, no red state and no hint that Enter is needed. Seen in `10-fill-alpha.png`. Add an inline "File not found" and a clear commit rule (Enter/blur). P1, S.

### F. Accessibility and visual

21. **Expose the UI to the accessibility layer.** Every accessibility tree I read for this window contained only the title bar controls, with none of the toolbar, stack rows or preview. The window had focus and was visible. If screen readers see the same, the app is unusable with VoiceOver. This may be Flutter's lazy semantics, so verify with VoiceOver first. P1, M.
22. **Raise secondary text contrast.** Row subtitles, the footer hint and the disabled Run label are dim grey on near-black. Measure against the painted background and aim for WCAG AA. Seen in `02-stack-loaded-goblin.png`. P3, S.
23. **Harmonise surfaces.** The left panel is near-black while the right panel is a blue-grey, with a thin divider and different corner treatment from the dialogs. Pick one surface ramp. Seen in `02-stack-loaded-goblin.png`. P3, S.

## Bugs observed

- **B1. Image path field has no feedback and drifts from the loaded image.** See task 20. After I then reopened `goblin-axe.png` through the control socket, the field still read `goblin-xaxe.png` (`11-restored-path.png`). It updated normally after opening a different image (`12-transparent-checkerboard.png`). P2.
- **B2. Escape did not close Settings** in my test (unconfirmed, see task 19).
- **B3. CLI panics on a closed pipe.** `bedabelizer app call … | head -c N` printed "failed printing to stdout: Broken pipe" with a Rust panic backtrace note. Cosmetic, but ugly for scripts.
- **B4. `bedabelizer app add save` inserted at the top of the stack** when line 1 was selected (`16-after-move-up.png`). I did not check which position is documented; `docs/AGENTS.md` shows `--after end` for appending, so confirm the default.
- **B5. Dry run wording.** `bedabelizer app run --dry-run` printed "dry run, written: 3" and "Written <in> <out>" per file. "Would write" is clearer. (CLI output; the in-app dialog wording was not seen.)
- **B6. Version label.** The installed `/Applications/bedabelizer.app` has `CFBundleShortVersionString` 1.0.0 (built Dec 3), while the engine and window report 0.1.0. Not a code bug, but confusing when comparing builds.

## Screenshot index

| File | Shows |
| --- | --- |
| `screenshots/01-empty-state.png` | Empty state (installed 1.0.0 build) |
| `screenshots/02-stack-loaded-goblin.png` | Owner's `2-ReFraming.bdstack` + `goblin-axe.png` |
| `screenshots/03-settings-dialog.png` | Settings |
| `screenshots/05-options-extend-canvas.png` | Options dialog |
| `screenshots/06-add-operation-menu.png` | Add operation |
| `screenshots/07-compare.png` | Compare, Before/After |
| `screenshots/09-typed-in-path.png` | Path field focused |
| `screenshots/10-fill-alpha.png` | Fill alpha on; path shows `goblin-xaxe.png` |
| `screenshots/11-restored-path.png` | Path field stale after reopening |
| `screenshots/12-transparent-checkerboard.png` | Transparent result, selection overlay, wrapped path |
| `screenshots/13-point-selected-marker.png` | Point marker, zoom 30% |
| `screenshots/14-point-dragged.png` | After a synthetic drag (no change seen) |
| `screenshots/15-zoomed-in.png` | 50% with Fit shown |
| `screenshots/16-after-move-up.png` | 66%, clipped picture |

The scratch build output was removed after this review.
