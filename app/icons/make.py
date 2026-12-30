"""Draws the Songjar icon at every size. Run: python icons/make.py"""
import struct, zlib, os
os.chdir(os.path.dirname(os.path.abspath(__file__)))
def ell(cx, cy, rx, ry): return lambda x, y: ((x-cx)/rx)**2 + ((y-cy)/ry)**2 <= 1
def box(x0, y0, x1, y1, r):
    def f(x, y):
        dx, dy = max(x0+r-x, 0, x-x1+r), max(y0+r-y, 0, y-y1+r)
        return x0 <= x <= x1 and y0 <= y <= y1 and dx*dx+dy*dy <= r*r
    return f
c = lambda h: tuple(int(h[i:i+2], 16) for i in (0, 2, 4))
S = [(box(4, 8.5, 28, 31, 5.5), c('6a323a')), (box(7, 1, 25, 7.5, 1.8), c('f3e3cc'))]
for i, y in enumerate((26, 21.5, 17)):
    a, b = (c('f0a35e'), c('a86a38')) if i == 1 else (c('e4506a'), c('9c3248'))
    S += [(ell(16, y+1.6, 9, 2.8), b), (ell(16, y, 9, 2.8), a)]
S += [(ell(16, 17, 3, .95), c('f3e3cc'))]
def png(n, q=3):
    k, rows = 32/(n*q), []
    for py in range(n):
        row = bytearray(b'\0')
        for px in range(n):
            r = g = b = a = 0
            for sy in range(q):
                for sx in range(q):
                    x, y, hit = (px*q+sx+.5)*k, (py*q+sy+.5)*k, None
                    for f, col in S:
                        if f(x, y): hit = col
                    if hit: r += hit[0]; g += hit[1]; b += hit[2]; a += 1
            row += bytes((r//a, g//a, b//a, a*255//(q*q))) if a else b'\0\0\0\0'
        rows.append(bytes(row))
    ch = lambda t, d: struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t+d))
    return b'\x89PNG\r\n\x1a\n' + ch(b'IHDR', struct.pack('>IIBBBBB', n, n, 8, 6, 0, 0, 0)) + ch(b'IDAT', zlib.compress(b''.join(rows), 9)) + ch(b'IEND', b'')
P = {n: png(n) for n in (16, 32, 48, 128, 256, 512)}
for name, n in (('32x32', 32), ('128x128', 128), ('128x128@2x', 256), ('icon', 512)): open(name+'.png', 'wb').write(P[n])
ico, off = [16, 32, 48, 256], 6 + 16*4
head = struct.pack('<HHH', 0, 1, 4)
for n in ico: head += struct.pack('<BBBBHHII', n % 256, n % 256, 0, 0, 1, 32, len(P[n]), off); off += len(P[n])
open('icon.ico', 'wb').write(head + b''.join(P[n] for n in ico))
body = b''.join(t + struct.pack('>I', len(P[n])+8) + P[n] for t, n in ((b'ic07', 128), (b'ic08', 256), (b'ic09', 512)))
open('icon.icns', 'wb').write(b'icns' + struct.pack('>I', len(body)+8) + body)
