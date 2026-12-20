#!/usr/bin/env python3
"""Export a Laya checkpoint (`convaiinnovations/laya`) to ONNX + tokenizer.json.

Usage:
    pip install "laya[onnx]" onnx
    python3 scripts/export_laya_onnx.py --model convaiinnovations/laya --out ~/.switchboard/models/laya
"""

import argparse
from pathlib import Path

import torch
from laya import Agent
from laya.common import QTYPES, build_sequence


def main() -> None:
    parser = argparse.ArgumentParser(description="Export Laya Agent to ONNX")
    parser.add_argument("--model", default="convaiinnovations/laya")
    parser.add_argument("--out", default=str(Path.home() / ".switchboard/models/laya"))
    parser.add_argument("--max-len", type=int, default=512)
    args = parser.parse_args()

    out_dir = Path(args.out).expanduser()
    out_dir.mkdir(parents=True, exist_ok=True)

    agent = Agent(args.model, device="cpu")
    agent.model.eval()
    agent.tok.save_pretrained(out_dir)

    sample_q = {
        "t": "choice",
        "ins": "Route this coding task to the appropriate model tier.",
        "crit": {
            "fast": "trivial typo, rename, comment, or formatting",
            "balanced": "standard feature, bugfix, or unit test",
            "deep": "architecture, multi-file refactor, or complex debugging",
        },
    }
    ids, markers = build_sequence(
        agent.tok,
        "Refactor retry loop across switchboard-core",
        sample_q,
        max_len=args.max_len,
    )

    input_ids = torch.tensor([ids], dtype=torch.long)
    attention_mask = torch.ones_like(input_ids)
    marker_pos = torch.tensor([markers], dtype=torch.long)
    marker_mask = torch.ones_like(marker_pos, dtype=torch.bool)
    qtype = torch.tensor([QTYPES["choice"]], dtype=torch.long)

    onnx_path = out_dir / "model.onnx"
    torch.onnx.export(
        agent.model,
        (input_ids, attention_mask, marker_pos, marker_mask, qtype),
        str(onnx_path),
        input_names=["input_ids", "attention_mask", "marker_pos", "marker_mask", "qtype"],
        output_names=["logits"],
        dynamic_axes={
            "input_ids": {0: "batch", 1: "seq"},
            "attention_mask": {0: "batch", 1: "seq"},
            "marker_pos": {0: "batch", 1: "k"},
            "marker_mask": {0: "batch", 1: "k"},
            "qtype": {0: "batch"},
            "logits": {0: "batch", 1: "k"},
        },
        opset_version=18,
    )
    print(f"Exported {onnx_path} and tokenizer.json to {out_dir}")


if __name__ == "__main__":
    main()
