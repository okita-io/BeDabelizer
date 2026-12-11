# Using BeDabelizer from an agent

An AI agent or a script can drive BeDabelizer in two ways. Both use the same editing
engine, so a stack built either way behaves the same.

| Way | What it does | Use it when |
| --- | --- | --- |
| The open app | Commands go to the app window. The user sees every change appear, and the window follows edits made from outside. | A person and an agent work on the same stack. |
| Headless | The agent works on its own session inside the tool process. No window. | Unattended jobs. |

## Switch control on in the app

Agents cannot control the app until the user allows it. In the app bar, turn on
**Allow agents to control this app**. The app then listens on a local socket and the switch
shows it is on. Turn the switch off to stop. Starting the app with `BEDABELIZER_CONTROL=1`
switches it on at launch.

The socket is a file with mode 0600 in a folder with mode 0700, so only the same user can
connect. It carries no network traffic. The folder is `$XDG_RUNTIME_DIR/bedabelizer`, or
`<temp dir>/bedabelizer-<user>`, or the folder in `BEDABELIZER_CONTROL_DIR`.

Windows is not supported yet: the control socket needs a Unix domain socket, and a
named-pipe transport is not written. The headless mode of the MCP server works everywhere.

## The command line

`bedabelizer app` talks to the open app. It finds the newest running app on its own, or you
can name one with `--socket`.

```
bedabelizer app status
bedabelizer app stack
bedabelizer app add resize_pct -p percent=50 -p filter=nearest
bedabelizer app add save -p if_exists=overwrite --after end
bedabelizer app set l2 percent=25            # merge into the current values
bedabelizer app enable l2 --off
bedabelizer app remove l2
bedabelizer app open ~/Pictures/photo.jpg
bedabelizer app preview --out preview.png
bedabelizer app run --in ~/Pictures/in --out ~/Pictures/out --dry-run
bedabelizer app undo
bedabelizer app call '{"op":"state"}'        # any raw request
```

Where `add` puts the new line (the same for the window's `[+]`, the CLI and the MCP
`stack_add`): directly below the selected line, or at the end when nothing is selected. The
new line becomes the selection, so repeated adds stack downward in order. `--after <id>`,
`--after start` and `--after end` override this; `stack_add` takes the same values in `after`.
With line 1 selected, a plain add lands as line 2, not at the end. Use `--after end` for a
Save line when the selection may be anywhere.

Parameter values are read as JSON when they parse (`rect=[0,0,100,100]`) and as text
otherwise. An app error exits with 1, and a missing app exits with 4 and says how to turn
control on.

## The MCP server

`bedabelizer-mcp` is a [Model Context Protocol](https://modelcontextprotocol.io) server
over standard input and output. It uses the open app when one accepts commands, and a
headless session otherwise.

```json
{
  "mcpServers": {
    "bedabelizer": {
      "command": "bedabelizer-mcp",
      "args": ["--root", "/Users/me/Pictures"]
    }
  }
}
```

| Flag | Meaning |
| --- | --- |
| `--root DIR` | A folder the agent may read and write. Repeat for more. Default: the folder the server starts in. |
| `--unrestricted` | Allow any path the user can reach. |
| `--app` | Require the open app. Fail if none accepts commands. |
| `--local` | Use a headless session even if the app is open. |
| `--socket PATH` | Talk to one specific app. |

### Tools

| Tool | What it does |
| --- | --- |
| `info` | Version, mode (`app` or `local`), allowed folders, open image. |
| `list_operations`, `describe_operation` | Find operations and read their parameters. |
| `stack_get` | The stack with each line's id, parameters, and alerts. |
| `stack_new`, `stack_add`, `stack_update`, `stack_remove`, `stack_move`, `stack_history` | Edit the stack. Every edit can be undone. |
| `stack_load`, `stack_export` | Read and write `.bdstack` files, or pass a stack inline. |
| `inspect_image`, `open_image` | Look at an image and make it the one previews use. |
| `preview` | A picture of the result through the stack, or through one line. |
| `run` | Run the stack over a folder or one image into an output folder. Supports `dry_run`. |

Every tool returns structured data. `preview` also returns the picture as an image block.
A tool that fails returns `isError: true` with the engine's error code and message, so the
agent can correct itself. Alerts in `stack_get` explain why a line was skipped.

`run` reports progress when the client sends a progress token, and a cancel from the client
stops the batch. Cancelling a `preview` stops the render at the next line.

### Safety

- Every path the agent names is resolved (`..` removed, symlinks followed) and must lie
  inside an allowed folder. This covers images, stacks, and output folders.
- Source images are never modified, and a run refuses to write over the image it is reading.
- `stack_export` will not replace an existing file unless `overwrite` is true.
- A `Save` line with `if_exists: overwrite` can replace files inside the output folder, so
  point `run` at a folder you can afford to overwrite.
- In app mode the agent can change the open image and the stack the user sees. The user
  can undo with the app's Undo button.

## How it fits together

```
agent ──MCP──▶ bedabelizer-mcp ──┐
script ─CLI──▶ bedabelizer app ──┼─▶ control socket ─▶ app window (engine in process)
                                 └─▶ headless session (MCP only)
```

Everything speaks the same one-line JSON requests the window itself uses. The window asks
the engine whether the document changed (`wait_change`) and redraws when an outside client
edited it.
