// node has no crypto.subtle.timingSafeEqual, and this one is not constant time
const bytes = (v: ArrayBufferView | ArrayBuffer) =>
  ArrayBuffer.isView(v) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength) : new Uint8Array(v);

Object.defineProperty(crypto.subtle, "timingSafeEqual", {
  value: (a: ArrayBufferView | ArrayBuffer, b: ArrayBufferView | ArrayBuffer) => {
    const [x, y] = [bytes(a), bytes(b)];
    return x.length === y.length && x.every((v, i) => v === y[i]);
  },
});
