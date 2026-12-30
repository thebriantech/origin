"""Compare CPU visual retrieval on local scikit-image 0.25.2 examples."""
import argparse
import json
import statistics
import time
from pathlib import Path

import numpy as np
import onnxruntime as ort
import psutil
from PIL import Image, ImageOps
from tokenizers import Tokenizer

# Manually paired prompts. One expected source per row.
LABELS = [
    ("astronaut.png", "a woman in a space suit", "một phụ nữ mặc đồ phi hành gia"),
    ("camera.png", "a man with a camera on a tripod", "người đàn ông bên máy ảnh đặt trên chân máy"),
    ("coffee.png", "a cup of coffee on a table", "một tách cà phê trên bàn"),
    ("chelsea.png", "a striped cat", "một con mèo vằn"),
    ("coins.png", "rows of coins", "những đồng xu xếp thành hàng"),
    ("rocket.jpg", "a rocket on a launch pad", "tên lửa trên bệ phóng"),
    ("horse.png", "a horse silhouette", "bóng một con ngựa"),
    ("motorcycle_left.png", "a parked motorcycle", "một chiếc xe máy đang đỗ"),
    ("hubble_deep_field.jpg", "galaxies in deep space", "những thiên hà trong vũ trụ"),
    ("grass.png", "a patch of grass", "một bãi cỏ"),
    ("brick.png", "a brick wall", "bức tường gạch"),
    ("moon.png", "craters on the moon", "những miệng hố trên mặt trăng"),
]


def normalized(x):
    x = np.asarray(x, dtype=np.float32)
    norms = np.linalg.norm(x, axis=-1, keepdims=True)
    assert np.isfinite(x).all() and np.all(norms > 0)
    return x / norms


def session(path):
    opt = ort.SessionOptions()
    opt.intra_op_num_threads = 2
    opt.inter_op_num_threads = 1
    return ort.InferenceSession(str(path), opt, providers=["CPUExecutionProvider"])


def measure(fn, inputs):
    fn(inputs[0])
    latency, results = [], []
    for x in inputs:
        start = time.perf_counter()
        results.append(fn(x))
        latency.append(1000 * (time.perf_counter() - start))
    return normalized(results), round(statistics.median(latency), 2)


def evaluate(models, data, model):
    siglip = model == "siglip2"
    multi = model == "multilingual"
    folder = models / model
    image_folder = models / ("clip" if multi else model)
    config = json.loads((image_folder / "preprocessor_config.json").read_text())
    pictures = [Image.open(data / name).convert("RGB") for name, _, _ in LABELS]
    crops = [p.crop((p.width//5, p.height//5, p.width*4//5, p.height*4//5)) for p in pictures]
    vision = session(image_folder / "onnx/vision_model_quantized.onnx")

    def encode_image(p):
        size = (224, 224)
        p = (p.resize(size, Image.Resampling.BILINEAR) if siglip else
             ImageOps.fit(p, size, Image.Resampling.BICUBIC))
        x = (np.asarray(p, dtype=np.float32) / 255 - config["image_mean"]) / config["image_std"]
        name = "pooler_output" if siglip else "image_embeds"
        return vision.run([name], {"pixel_values": x.transpose(2, 0, 1)[None].astype("f")})[0][0]

    gallery, image_ms = measure(encode_image, pictures)
    query, _ = measure(encode_image, crops)
    tokenizer = Tokenizer.from_file(str(folder / "tokenizer.json"))
    text = session(folder / ("onnx/model_quint8_avx2.onnx" if multi else "onnx/text_model_quantized.onnx"))
    if multi:
        from safetensors.numpy import load_file
        projection = next(iter(load_file(str(folder / "2_Dense/model.safetensors")).values()))
        assert projection.shape == (512, 768)

    def encode_text(prompt):
        tokens = tokenizer.encode(prompt.lower() if siglip else prompt)
        values = {"input_ids": tokens.ids, "attention_mask": tokens.attention_mask,
                  "token_type_ids": tokens.type_ids}
        feed = {x.name: np.array([values[x.name]], dtype=np.int64) for x in text.get_inputs()}
        if multi:
            out = text.run(None, feed)[0][0]
            return projection @ out[np.array(tokens.attention_mask, dtype=bool)].mean(axis=0)
        return text.run(["pooler_output" if siglip else "text_embeds"], feed)[0][0]

    prompts = [row[i] for i in (1, 2) for row in LABELS]
    vectors, text_ms = measure(encode_text, prompts)
    print(model, "image_ms", image_ms, "text_ms", text_ms,
          "rss_mib", round(psutil.Process().memory_info().rss / 2**20, 1))
    for key, v in zip(("crop", "en", "vi"), (query, *np.split(vectors, 2))):
        ranked = np.argsort(-(v @ gallery.T), axis=1)
        rank = np.argmax(ranked == np.arange(len(LABELS))[:, None], axis=1) + 1
        print(key, "top1", int((rank == 1).sum()), "top3", int((rank <= 3).sum()),
              "ranks", rank.tolist())


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("models", type=Path)
    parser.add_argument("data", type=Path)
    parser.add_argument("model", choices=["siglip2", "clip", "multilingual"])
    args = parser.parse_args()
    evaluate(args.models, args.data, args.model)
