import base64
import json
import struct
import zipfile


def make_fixtures(root):
    triangle = ((0, 0, 0), (10, 0, 0), (0, 10, 0))
    facet = struct.pack("<12fH", 0, 0, 1, *(value for point in triangle for value in point), 0)

    def binary_stl(count):
        return bytes(80) + struct.pack("<I", count) + facet * count

    gcode = b"M83\nG1 Z0.2 F1200\nG1 X10 E1\nG1 Y10 E1\nG1 X0 E1\nG1 Y0 E1\n"
    bg_header = b"GCDE" + struct.pack("<IH", 1, 0)
    bg_path = struct.pack("<HHIH", 1, 0, len(gcode), 0) + gcode
    qoi = b"qoif" + struct.pack(">IIBB", 3, 2, 4, 0) + b"\xfe\xff\x00\x00\xc4" + bytes(7) + b"\x01"
    width, height = 4097, 4096
    runs, remainder = divmod(width * height, 62)
    large_qoi = b"qoif" + struct.pack(">IIBB", width, height, 4, 0)
    large_qoi += b"\xfd" * runs + bytes([0xC0 + remainder - 1]) + bytes(7) + b"\x01"
    bg_large_qoi = struct.pack("<HHIHHH", 5, 0, len(large_qoi), 2, width, height) + large_qoi
    bg_qoi = struct.pack("<HHIHHH", 5, 0, len(qoi), 2, 3, 2) + qoi
    blob = struct.pack("<9f", *(value for point in triangle for value in point))

    def gltf(uri=None):
        buffer = {"byteLength": len(blob)}
        if uri is not None:
            buffer["uri"] = uri
        return json.dumps({
            "asset": {"version": "2.0"},
            "buffers": [buffer],
            "bufferViews": [{"buffer": 0, "byteLength": len(blob)}],
            "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"}],
            "meshes": [{"primitives": [{"attributes": {"POSITION": 0}}]}],
        }).encode()

    def glb_chunk(tag, payload):
        payload += b" " * (-len(payload) % 4)
        return struct.pack("<I4s", len(payload), tag) + payload

    chunks = glb_chunk(b"JSON", gltf()) + glb_chunk(b"BIN\0", blob)
    coordinates = "".join(
        f"<vertex><coordinates><x>{x}</x><y>{y}</y><z>{z}</z></coordinates></vertex>"
        for x, y, z in triangle
    )
    amf = f"<amf><object id='1'><mesh><vertices>{coordinates}</vertices><volume><triangle><v1>0</v1><v2>1</v2><v3>2</v3></triangle></volume></mesh></object></amf>"

    images = {
        "binary.STL": (binary_stl(1), (256, 256)),
        "ascii.stl": (b"solid part\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 10 0 0\nvertex 0 10 0\nendloop\nendfacet\nendsolid part\n", (256, 256)),
        "part.obj": (b"v 0 0 0\nv 10 0 0\nv 0 10 0\nf 1 2 3\n", (256, 256)),
        "part.ply": (b"ply\nformat ascii 1.0\nelement vertex 3\nproperty float x\nproperty float y\nproperty float z\nelement face 1\nproperty list uchar int vertex_indices\nend_header\n0 0 0\n10 0 0\n0 10 0\n3 0 1 2\n", (256, 256)),
        "part.glb": (struct.pack("<4sII", b"glTF", 2, 12 + len(chunks)) + chunks, (256, 256)),
        "part.gltf": (gltf("data:application/octet-stream;base64," + base64.b64encode(blob).decode()), (256, 256)),
        "sibling.gltf": (gltf("sibling.bin"), None),
        "part.amf": (amf.encode(), (256, 256)),
        "path.gcode": (gcode, (256, 256)),
        "path.gco": (gcode, (256, 256)),
        "path.bgcode": (bg_header + bg_path, (256, 256)),
        "embedded.bgcode": (bg_header + bg_qoi + bg_path, (3, 2)),
        "over-pixel-budget.bgcode": (bg_header + bg_large_qoi + bg_path, (256, 256)),
        "ambiguous.g": (gcode, None),
        "part.webp": (base64.b64decode("UklGRhwAAABXRUJQVlA4TA8AAAAvAkAAAAcQ/Y/+ByKi/wEA"), (3, 2)),
        "part.qoi": (qoi, (3, 2)),
        "bad.qoi": (qoi[:-1], None),
        "bad.webp": (b"RIFF\x10\x00\x00\x00WEBPbad", None),
        "large-dim.qoi": (qoi[:4] + b"\xff" * 4 + qoi[8:], None),
        "over-triangles.stl": (binary_stl(500_001), None),
    }
    for name, (content, _) in images.items():
        (root / name).write_bytes(content)
    (root / "sibling.bin").write_bytes(blob)
    with (root / "large.stl").open("wb") as file:
        file.truncate(32 * 1024 * 1024 + 1)
    with zipfile.ZipFile(root / "expanded.3mf", "w", zipfile.ZIP_DEFLATED) as archive:
        with archive.open("3D/3dmodel.model", "w") as member:
            zeros = bytes(1024 * 1024)
            for _ in range(64):
                member.write(zeros)
            member.write(b"x")
    return {name: dimensions for name, (_, dimensions) in images.items()} | {
        "large.stl": None, "expanded.3mf": None,
    }
