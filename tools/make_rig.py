"""Builds web/heads/rig.bin, the skeleton and face movements shared by every 3D head.

The file derives from the FLAME head model, whose licence does not allow it to be redistributed, so it is not in this
repository. Read the licence first (https://flame.is.tue.mpg.de/modellicense.html), then download the 117 MB
LAM_human_model.tar that LAM publishes at https://huggingface.co/3DAIGC/LAM-assets and run, from the project folder:

    pip install numpy scipy
    python tools/make_rig.py path/to/LAM_human_model.tar

Nothing from the pickle inside the archive is executed.
"""
import io, json, os, pickle, struct, sys, tarfile
import numpy as np, scipy.sparse as sp

DIR = "pretrained_models/human_model_files/flame_assets/flame/"
# The order of the shapes in flame_arkit_bs.npy.
NAMES = """
browDownLeft browDownRight browInnerUp browOuterUpLeft browOuterUpRight cheekPuff cheekSquintLeft
cheekSquintRight eyeBlinkLeft eyeBlinkRight eyeLookDownLeft eyeLookDownRight eyeLookInLeft eyeLookInRight
eyeLookOutLeft eyeLookOutRight eyeLookUpLeft eyeLookUpRight eyeSquintLeft eyeSquintRight eyeWideLeft
eyeWideRight jawForward jawLeft jawOpen jawRight mouthClose mouthDimpleLeft mouthDimpleRight mouthFrownLeft
mouthFrownRight mouthFunnel mouthLeft mouthLowerDownLeft mouthLowerDownRight mouthPressLeft mouthPressRight
mouthPucker mouthRight mouthRollLower mouthRollUpper mouthShrugLower mouthShrugUpper mouthSmileLeft
mouthSmileRight mouthStretchLeft mouthStretchRight mouthUpperUpLeft mouthUpperUpRight noseSneerLeft
noseSneerRight tongueOut
""".split()


class Chumpy:
    def __setstate__(self, state):
        self.__dict__.update(state if isinstance(state, dict) else {})


class Safe(pickle.Unpickler):
    def find_class(self, module, name):
        if (module, name) == ("chumpy.ch", "Ch"):
            return Chumpy
        if (module, name) in (("__builtin__", "set"), ("builtins", "set")):
            return set
        if name == "csc_matrix":
            return sp.csc_matrix
        if name == "_reconstruct" and module.startswith("numpy"):
            return np.zeros(0).__reduce__()[0]
        if module == "numpy" and name in ("dtype", "ndarray"):
            return getattr(np, name)
        raise pickle.UnpicklingError(f"blocked {module}.{name}")


def array(x):
    if isinstance(x, Chumpy):
        x = x.__dict__["x"]
    return np.asarray(x.todense()) if sp.issparse(x) else np.asarray(x)


def main(tar, out):
    with tarfile.open(tar) as t:
        read = lambda name: io.BytesIO(t.extractfile(DIR + name).read())
        model = Safe(read("flame2023.pkl"), encoding="latin1").load()
        shapes = np.load(read("flame_arkit_bs.npy")).astype(np.float64)
    faces, weights = array(model["f"]).astype(np.int64), array(model["weights"]).astype(np.float64)
    # One level of subdivision: a new point in the middle of every edge, 5,023 -> 20,018.
    edges = np.unique(np.sort(np.concatenate([faces[:, [0, 1]], faces[:, [1, 2]], faces[:, [2, 0]]]), 1), axis=0)
    up = lambda x: np.concatenate([x, (x[edges[:, 0]] + x[edges[:, 1]]) / 2])
    weights, shapes = up(weights), np.stack([up(s) for s in shapes])
    scale = np.abs(shapes).max() / 32767
    head = json.dumps({"n": len(weights), "shapes": len(shapes), "names": NAMES, "scale": scale}).encode()
    head += b" " * (-len(head) % 4)
    os.makedirs(os.path.dirname(out), exist_ok=True)
    with open(out, "wb") as f:
        f.write(b"RIG0" + struct.pack("<I", len(head)) + head)
        f.write(weights.astype("<f4").tobytes() + (shapes / scale).round().astype("<i2").tobytes())
    print(f"Wrote {out} ({os.path.getsize(out):,} bytes). Now run: cargo build --release")


if __name__ == "__main__":
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    main(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else os.path.join(root, "web", "heads", "rig.bin"))
