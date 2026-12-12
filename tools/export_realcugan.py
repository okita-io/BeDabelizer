"""Export Real-CUGAN (conservative 2x and 4x) to ONNX from bilibili's official weights.

Why this exists: the only ONNX conversion on Hugging Face (Hoshino-Yumetsuki/Real-CUGAN-ONNX)
states no licence, so the app does not pin it. This script rebuilds the same files from
sources that do carry a licence:

- Code: `upcunet_v3.py` from bilibili/ailab at commit
  680c4a26444f0ff2c7c6bae3b0712f3b478c8184 (Real-CUGAN/, MIT, "Copyright (c) 2022 bilibili").
- Weights: `updated_weights.zip` from bilibili's own GitHub release "Real-CUGAN"
  (https://github.com/bilibili/ailab/releases/download/Real-CUGAN/updated_weights.zip,
  SHA-256 99a8ce2e4a6ce0548668879f148b3db3e143201d3df42c825a4143490396da53), released in the
  same MIT repository.

The graph is upstream's untiled path (`tile_mode=0`) with two changes, both outside the
weights: an `alpha` input (enhancement strength) that scales the output of `unet2.conv4`, the
place the Windows package and the existing conversion apply it, and 8-bit output (round and
clamp, as upstream's `tensor2np`). Inputs `image` float32 [N, 3, H, W] in 0..1 and `alpha`
float32 scalar; output `output` uint8 [N, 3, sH, sW]. Opset 17, dynamic height and width.

Usage (Python 3.12, torch, onnx):
    python tools/export_realcugan.py --weights updated_weights --upcunet upcunet_v3.py --out out/
"""

import argparse
import hashlib
import importlib.util
import os

import torch
import torch.nn.functional as F


def load_upcunet(path):
    spec = importlib.util.spec_from_file_location("upcunet_v3", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def unet2_with_alpha(unet2, x, alpha):
    """UNet2.forward from upcunet_v3.py, with conv4's output scaled by alpha."""
    x1 = unet2.conv1(x)
    x2 = unet2.conv1_down(x1)
    x2 = F.leaky_relu(x2, 0.1)
    x2 = unet2.conv2(x2)
    x3 = unet2.conv2_down(x2)
    x3 = F.leaky_relu(x3, 0.1)
    x3 = unet2.conv3(x3)
    x3 = unet2.conv3_up(x3)
    x3 = F.leaky_relu(x3, 0.1)
    x2 = F.pad(x2, (-4, -4, -4, -4))
    x4 = unet2.conv4(x2 + x3) * alpha
    x4 = unet2.conv4_up(x4)
    x4 = F.leaky_relu(x4, 0.1)
    x1 = F.pad(x1, (-16, -16, -16, -16))
    x5 = unet2.conv5(x1 + x4)
    x5 = F.leaky_relu(x5, 0.1)
    return unet2.conv_bottom(x5)


class Export(torch.nn.Module):
    """`tile_mode=0` of UpCunet2x / UpCunet4x, plus alpha and 8-bit output."""

    def __init__(self, network, scale):
        super().__init__()
        self.network = network
        self.scale = scale

    def forward(self, image, alpha):
        n, c, h0, w0 = image.shape
        net = self.network
        ph = ((h0 - 1) // 2 + 1) * 2
        pw = ((w0 - 1) // 2 + 1) * 2
        pad = 18 if self.scale == 2 else 19
        x = F.pad(image, (pad, pad + pw - w0, pad, pad + ph - h0), "reflect")
        x = net.unet1.forward(x)
        x0 = unet2_with_alpha(net.unet2, x, alpha)
        x1 = F.pad(x, (-20, -20, -20, -20))
        x = torch.add(x0, x1)
        if self.scale == 4:
            x = net.conv_final(x)
            x = F.pad(x, (-1, -1, -1, -1))
            x = net.ps(x)
        x = x[:, :, : h0 * self.scale, : w0 * self.scale]
        if self.scale == 4:
            x = x + F.interpolate(image, scale_factor=4, mode="nearest")
        return (x * 255.0).round().clamp(0, 255).to(torch.uint8)


def sha256(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        for block in iter(lambda: handle.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--weights", required=True, help="folder from updated_weights.zip")
    parser.add_argument("--upcunet", required=True, help="upcunet_v3.py at the pinned commit")
    parser.add_argument("--out", required=True)
    args = parser.parse_args()
    upcunet = load_upcunet(args.upcunet)
    os.makedirs(args.out, exist_ok=True)
    for scale, name in [(2, "up2x-latest-conservative"), (4, "up4x-latest-conservative")]:
        weights = os.path.join(args.weights, f"{name}.pth")
        network = getattr(upcunet, f"UpCunet{scale}x")()
        network.load_state_dict(torch.load(weights, map_location="cpu"), strict=True)
        model = Export(network, scale).eval()
        image = torch.rand(1, 3, 64, 64)
        alpha = torch.tensor(1.0)
        target = os.path.join(args.out, f"{name}.onnx")
        torch.onnx.export(
            model,
            (image, alpha),
            target,
            input_names=["image", "alpha"],
            output_names=["output"],
            dynamic_axes={
                "image": {0: "batch", 2: "height", 3: "width"},
                "output": {0: "batch", 2: "out_height", 3: "out_width"},
            },
            opset_version=17,
            dynamo=False,
        )
        print(f"{target} {os.path.getsize(target)} bytes sha256 {sha256(target)} (weights {sha256(weights)})")


if __name__ == "__main__":
    main()
