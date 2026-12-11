// Preferences saved in the browser before the name RustMail («orbita.*» and
// «orbita-*» keys): copied once to the new «rustmail.*» / «rustmail-*» keys and the old ones
// deleted. The Vault's local database («orbita-boveda») is NOT touched: it stores encrypted keys
// and keeps its name.

const OLD = /^orbita([.-])/;

export function migrateLegacyStorage(stores: Storage[] = [localStorage, sessionStorage]): number {
  let moved = 0;
  for (const st of stores) {
    try {
      const keys: string[] = [];
      for (let i = 0; i < st.length; i++) {
        const k = st.key(i);
        if (k && OLD.test(k)) keys.push(k);
      }
      for (const k of keys) {
        const nk = k.replace(OLD, "rustmail$1");
        const v = st.getItem(k);
        if (v !== null && st.getItem(nk) === null) st.setItem(nk, v);
        st.removeItem(k);
        moved++;
      }
    } catch {
      // Storage unavailable (private mode, quota): not serious, the defaults are used.
    }
  }
  return moved;
}
