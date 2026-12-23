import json
import struct

import numpy as np


class PackedGlb:
    def __init__(self, path):
        data = path.read_bytes()
        end = 20 + struct.unpack_from('<I', data, 12)[0]
        self.parts = {}
        self.doc = json.loads(data[20:end])
        self.buf = bytearray(data[end + 8:])
        self.nodes = self.doc['nodes']

    def array(self, index):
        a = self.doc['accessors'][index]
        view = self.doc['bufferViews'][a['bufferView']]
        dtype = {5121: 'u1', 5123: '<u2', 5125: '<u4', 5126: '<f4'}[a['componentType']]
        width = {'SCALAR': 1, 'VEC2': 2, 'VEC3': 3, 'VEC4': 4, 'MAT4': 16}[a['type']]
        if 'byteStride' in view or a.get('byteOffset', 0):
            raise ValueError('Expected packed accessors')
        part = self.parts.get(a['bufferView'])
        offset = view.get('byteOffset', 0) if part is None else 0
        source = self.buf if part is None else part
        return np.frombuffer(source, dtype, a['count'] * width, offset).reshape(-1, width)


    def replace(self, index, values):
        a = self.doc['accessors'][index]
        values = np.asarray(values, dtype=self.array(index).dtype)
        a['count'] = len(values)
        if 'min' in a:
            a['min'] = values.min(axis=0).tolist()
            a['max'] = values.max(axis=0).tolist()
        self.parts[a['bufferView']] = values.tobytes()

    def save(self, path):
        buf = bytearray()
        for i, view in enumerate(self.doc['bufferViews']):
            start = view.get('byteOffset', 0)
            part = self.parts.get(i, self.buf[start:start + view['byteLength']])
            view.update(byteOffset=len(buf), byteLength=len(part))
            buf.extend(part)
            buf.extend(bytes(-len(buf) % 4))
        self.doc['buffers'][0]['byteLength'] = len(buf)
        meta = json.dumps(self.doc, separators=(',', ':'), allow_nan=False).encode()
        meta += b' ' * (-len(meta) % 4)
        path.write_bytes(struct.pack('<4sIII4s', b'glTF', 2, 28 + len(meta) + len(buf), len(meta), b'JSON')
                         + meta + struct.pack('<I4s', len(buf), b'BIN\0') + buf)
