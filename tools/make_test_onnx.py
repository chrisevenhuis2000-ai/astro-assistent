"""Maakt de kleine ONNX-proefmodellen voor de tests van de stap "AI-model".

Dit zijn geen getrainde modellen: vaste, kleine gewichten waarvan de uitkomst
na te rekenen is. Draaien: python3 tools/make_test_onnx.py (nodig: onnx, numpy).
"""

import os

import numpy as np
import onnx
from onnx import TensorProto, helper, numpy_helper

OUT = os.path.join(os.path.dirname(__file__), "..", "rust", "crates", "nachtwacht-imaging", "tests", "data")


def save(name, nodes, inputs, outputs, inits):
    graph = helper.make_graph(nodes, name, inputs, outputs, inits)
    model = helper.make_model(graph, opset_imports=[helper.make_opsetid("", 13)])
    model.ir_version = 8
    onnx.checker.check_model(model)
    path = os.path.join(OUT, name + ".onnx")
    onnx.save(model, path)
    print(name, os.path.getsize(path), "bytes")


def info(name, shape):
    return helper.make_tensor_value_info(name, TensorProto.FLOAT, shape)


def box(channels):
    """3x3-gemiddelde per kanaal (geen menging tussen kanalen)."""
    w = np.zeros((channels, channels, 3, 3), dtype=np.float32)
    for c in range(channels):
        w[c, c] = 1.0 / 9.0
    return w


# 1. NCHW, vrije grootte, 3 kanalen: 3x3-gemiddelde
save(
    "blur_nchw",
    [helper.make_node("Conv", ["x", "w"], ["y"], pads=[1, 1, 1, 1])],
    [info("x", [1, 3, "h", "w"])],
    [info("y", [1, 3, "h", "w"])],
    [numpy_helper.from_array(box(3), "w")],
)

# 2. NHWC, vaste tegel van 64x64, 3 kanalen: hetzelfde gemiddelde
save(
    "blur_nhwc_64",
    [
        helper.make_node("Transpose", ["x"], ["a"], perm=[0, 3, 1, 2]),
        helper.make_node("Conv", ["a", "w"], ["b"], pads=[1, 1, 1, 1]),
        helper.make_node("Transpose", ["b"], ["y"], perm=[0, 2, 3, 1]),
    ],
    [info("x", [1, 64, 64, 3])],
    [info("y", [1, 64, 64, 3])],
    [numpy_helper.from_array(box(3), "w")],
)

# 3. mono, vrije grootte: halveren
save(
    "half_mono",
    [helper.make_node("Mul", ["x", "k"], ["y"])],
    [info("x", [1, 1, "h", "w"])],
    [info("y", [1, 1, "h", "w"])],
    [numpy_helper.from_array(np.array(0.5, dtype=np.float32), "k")],
)

# 4. "sterloos": een 5x5-minimum (-maxpool(-x)); haalt kleine heldere punten weg
save(
    "min5_nchw",
    [
        helper.make_node("Neg", ["x"], ["a"]),
        helper.make_node("MaxPool", ["a"], ["b"], kernel_shape=[5, 5], pads=[2, 2, 2, 2]),
        helper.make_node("Neg", ["b"], ["y"]),
    ],
    [info("x", [1, 3, "h", "w"])],
    [info("y", [1, 3, "h", "w"])],
    [],
)

# 5. een klein U-net (willekeurige vaste gewichten) met de lagen die echte modellen
#    gebruiken: Conv, Relu, MaxPool, Resize, ConvTranspose, Concat, Sigmoid, Add
rng = np.random.default_rng(7)


def rnd(*shape):
    return (rng.standard_normal(shape) * 0.2).astype(np.float32)


save(
    "unet_klein",
    [
        helper.make_node("Conv", ["x", "w1", "b1"], ["c1"], pads=[1, 1, 1, 1]),
        helper.make_node("Relu", ["c1"], ["r1"]),
        helper.make_node("MaxPool", ["r1"], ["p1"], kernel_shape=[2, 2], strides=[2, 2]),
        helper.make_node("Conv", ["p1", "w2", "b2"], ["c2"], pads=[1, 1, 1, 1]),
        helper.make_node("Relu", ["c2"], ["r2"]),
        helper.make_node("MaxPool", ["r2"], ["p2"], kernel_shape=[2, 2], strides=[2, 2]),
        helper.make_node("Conv", ["p2", "w3", "b3"], ["c3"], pads=[1, 1, 1, 1]),
        helper.make_node("Relu", ["c3"], ["r3"]),
        helper.make_node("ConvTranspose", ["r3", "wt"], ["u1"], kernel_shape=[2, 2], strides=[2, 2]),
        helper.make_node("Concat", ["u1", "r2"], ["k1"], axis=1),
        helper.make_node("Conv", ["k1", "w4", "b4"], ["c4"], pads=[1, 1, 1, 1]),
        helper.make_node("Relu", ["c4"], ["r4"]),
        helper.make_node("Resize", ["r4", "", "sc"], ["u2"], mode="nearest"),
        helper.make_node("Concat", ["u2", "r1"], ["k2"], axis=1),
        helper.make_node("Conv", ["k2", "w5", "b5"], ["c5"], pads=[1, 1, 1, 1]),
        helper.make_node("Add", ["c5", "x"], ["s"]),
        helper.make_node("Sigmoid", ["s"], ["y"]),
    ],
    [info("x", [1, 3, "h", "w"])],
    [info("y", [1, 3, "h", "w"])],
    [
        numpy_helper.from_array(rnd(8, 3, 3, 3), "w1"),
        numpy_helper.from_array(rnd(8), "b1"),
        numpy_helper.from_array(rnd(12, 8, 3, 3), "w2"),
        numpy_helper.from_array(rnd(12), "b2"),
        numpy_helper.from_array(rnd(16, 12, 3, 3), "w3"),
        numpy_helper.from_array(rnd(16), "b3"),
        numpy_helper.from_array(rnd(16, 12, 2, 2), "wt"),
        numpy_helper.from_array(rnd(8, 24, 3, 3), "w4"),
        numpy_helper.from_array(rnd(8), "b4"),
        numpy_helper.from_array(np.array([1, 1, 2, 2], dtype=np.float32), "sc"),
        numpy_helper.from_array(rnd(3, 16, 3, 3), "w5"),
        numpy_helper.from_array(rnd(3), "b5"),
    ],
)

# 6. fout model: de uitkomst is half zo groot als de invoer
save(
    "krimpt",
    [helper.make_node("MaxPool", ["x"], ["y"], kernel_shape=[2, 2], strides=[2, 2])],
    [info("x", [1, 3, "h", "w"])],
    [info("y", [1, 3, "h2", "w2"])],
    [],
)
