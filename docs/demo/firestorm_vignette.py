#!/usr/bin/env python3
"""Demo: a soft black vignette over a video, saving every 15th frame.

Each step below is what you would do in the window, written as the engine call the window
makes. Run it with the bridge built:

    cargo build -p bedabelizer-bridge        # in engine/
    python3 docs/demo/firestorm_vignette.py [video] [output folder]

Defaults: ~/Downloads/firestorm_00001_.mp4 and ~/Downloads.
"""
import ctypes
import json
import os
import sys

root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
lib = ctypes.CDLL(os.path.join(root, "engine/target/debug/libbedabelizer_bridge.dylib"))
lib.bd_call.restype = ctypes.c_void_p
lib.bd_call.argtypes = [ctypes.c_char_p]
lib.bd_free.argtypes = [ctypes.c_void_p]


def call(request):
    pointer = lib.bd_call(json.dumps(request).encode())
    reply = json.loads(ctypes.string_at(pointer).decode())
    lib.bd_free(pointer)
    if reply.get("ok") is not True:
        sys.exit(f"{request['op']} failed: {reply.get('message')}")
    return reply


def add(fn, **params):
    reply = call({"op": "insert", "fn": fn})
    line = reply["state"]["lines"][reply["state"]["selection"]]
    if params:
        call({"op": "params", "id": line["id"], "params": params})
    print(f"  + {fn} {params or ''}")
    return line["id"]


video = os.path.expanduser(sys.argv[1] if len(sys.argv) > 1 else "~/Downloads/firestorm_00001_.mp4")
out = os.path.expanduser(sys.argv[2] if len(sys.argv) > 2 else "~/Downloads")
STEP = 15

print("1. New stack, then open the video (Open image button, or drop the file)")
call({"op": "new"})
opened = call({"op": "video_frame", "path": video, "frame": 0, "quality": "full"})
frames = opened["video"]["frames"]
print(f"   {frames} frames, {opened['video']['width']}x{opened['video']['height']}")

print("2. Add the stack with + (each line is one catalog entry)")
add("create_layer", name="Vignette")  # a transparent layer that the next lines edit
add("select_none")                    # an empty selection ...
add("sel_invert")                     # ... inverted is the whole layer
add("color_preset", color="#000000ff")
add("fill_selected_color")            # the layer is now solid black
add("select_ellipse_pct", point=[50.0, 50.0], radius_x=35.0, radius_y=35.0)  # 70% across
add("delete_selected")                # cut the ellipse out of the black layer
add("blur_gauss", radius=40.0)        # soften the edge of the hole

print(f"3. Scroll through the video and save every {STEP}th frame (Save frame)")
os.makedirs(out, exist_ok=True)
saved = []
for frame in range(0, frames, STEP):
    call({"op": "video_frame", "path": video, "frame": frame, "quality": "full"})
    name = os.path.join(out, f"firestorm_vignette_{frame:05d}.png")
    call({"op": "export_image", "path": name})
    saved.append(name)
    print(f"  frame {frame:3d} -> {name}")
print(f"Saved {len(saved)} frames.")
