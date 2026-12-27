#!/usr/bin/env python3
"""Build a direct Topaz boot image. Use '-' for the built-in v4 header.

Usage: mkboot_ref.py <kernel.bin | kernel.gz> <ref-boot.img> <out.img> [--clamp-image-size]
  --clamp-image-size : ecrit la taille reelle du fichier dans le header ARM64 (offset 16)
                       a la place de __image_size (test si ABL refuse la taille 'virtuelle').
"""
import sys, struct, zlib
args = [a for a in sys.argv[1:] if not a.startswith("--")]
clamp = "--clamp-image-size" in sys.argv
kern, ref, out = args
k = open(kern, "rb").read()
if k[:2] != b"\x1f\x8b":                      # pas encore gzippe
    if clamp:
        k = bytearray(k); struct.pack_into("<Q", k, 16, len(k)); k = bytes(k)
    c = zlib.compressobj(9, zlib.DEFLATED, 31)
    k = c.compress(k) + c.flush()
if ref == "-":
    # Match the tested Topaz v4 metadata, with empty cmdline, ramdisk and signature.
    hdr = bytearray(4096)
    struct.pack_into("<8sIIII16xI", hdr, 0, b"ANDROID!", 0, 0, 0x22000199, 1584, 4)
else:
    with open(ref, "rb") as f:
        hdr = bytearray(f.read(4096))
    if len(hdr) != 4096:
        raise ValueError("short boot header")
assert hdr[:8] == b"ANDROID!" and struct.unpack("<I", hdr[40:44])[0] == 4, "ref doit etre un boot v4"
struct.pack_into("<I", hdr, 8, len(k))        # kernel_size
img = bytes(hdr) + k
img += b"\0" * ((-len(img)) % 4096)
open(out, "wb").write(img)
print(f"{out}: {len(img)} octets, kernel gz {len(k)}")
