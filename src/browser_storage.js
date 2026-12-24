{
  // Emscripten EM_ASM arguments are the operation, three UTF-8 slices
  // (app prefix, key, value) and a caller-owned result buffer.
  try {
    const decoder = new TextDecoder("utf-8", { ignoreBOM: true });
    const read = (addr, len) => decoder.decode(HEAPU8.subarray(addr, addr + len));
    const app = read($1, $2);
    const key = app + read($3, $4);
    const store = window.localStorage;
    let result;
    switch ($0) {
      case 0:
        store.setItem(key, read($5, $6));
        return 0;
      case 1:
        result = store.getItem(key);
        if (result === null) return -1;
        break;
      case 2:
        if (store.getItem(key) === null) return -1;
        store.removeItem(key);
        return 0;
      case 3: {
        const keys = [];
        for (let i = 0; i < store.length; ++i) {
          const name = store.key(i);
          if (name !== null && name.startsWith(key)) {
            const part = name.slice(app.length);
            if (part && !part.includes("\0")) keys.push(part);
          }
        }
        result = keys.join("\0");
        break;
      }
      default:
        return -2;
    }
    const encoded = new TextEncoder().encode(result);
    if (encoded.length <= $8) HEAPU8.set(encoded, $7);
    return encoded.length;
  } catch (error) {
    return error && error.name === "QuotaExceededError" ? -3 : -2;
  }
}
