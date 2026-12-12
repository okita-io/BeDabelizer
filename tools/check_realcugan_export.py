"""Check the exported Real-CUGAN ONNX files against upstream PyTorch (and, optionally, another
ONNX file of the same model). Prints the largest and mean difference in 8-bit levels.

    python tools/check_realcugan_export.py --weights updated_weights --upcunet upcunet_v3.py \
        --exported out/ [--other2x other-2x.onnx --other4x other-4x.onnx]
"""

import argparse
import os
import sys

import numpy as np
import onnxruntime as ort
import torch

sys.path.insert(0, os.path.dirname(__file__))
import export_realcugan as ex  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--weights", required=True)
    parser.add_argument("--upcunet", required=True)
    parser.add_argument("--exported", required=True)
    parser.add_argument("--other2x")
    parser.add_argument("--other4x")
    args = parser.parse_args()
    upcunet = ex.load_upcunet(args.upcunet)
    rng = np.random.default_rng(0)
    for scale, other in [(2, args.other2x), (4, args.other4x)]:
        name = f"up{scale}x-latest-conservative"
        mine = ort.InferenceSession(os.path.join(args.exported, f"{name}.onnx"))
        theirs = ort.InferenceSession(other) if other else None
        net = getattr(upcunet, f"UpCunet{scale}x")()
        net.load_state_dict(torch.load(os.path.join(args.weights, f"{name}.pth"), map_location="cpu"))
        net.eval()
        for h, w in [(64, 64), (97, 131)]:
            image = rng.random((1, 3, h, w), dtype=np.float32)
            for alpha in [1.0, 0.0, 1.5]:
                feed = {"image": image, "alpha": np.array(alpha, np.float32)}
                got = mine.run(None, feed)[0].astype(int)
                line = f"{scale}x {h}x{w} alpha {alpha}:"
                if theirs is not None:
                    want = theirs.run(None, feed)[0].astype(int)
                    line += f" vs other max {abs(got - want).max()} mean {abs(got - want).mean():.4f};"
                if alpha == 1.0:
                    with torch.no_grad():
                        ref = net(torch.from_numpy(image), 0)
                    ref = (ref * 255).round().clamp(0, 255).byte().numpy().astype(int)
                    line += f" vs upstream PyTorch max {abs(got - ref).max()} mean {abs(got - ref).mean():.4f}"
                print(line)


if __name__ == "__main__":
    main()
