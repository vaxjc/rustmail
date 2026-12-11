// Preferencias guardadas en el navegador antes de llamarse RustMail (claves «orbita.*» y
// «orbita-*»): se copian una vez a las claves nuevas «rustmail.*» / «rustmail-*» y se borran las
// antiguas. La base de datos local de la Bóveda («orbita-boveda») NO se toca: guarda claves cifradas
// y conserva su nombre.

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
      // Almacenamiento no disponible (modo privado, cuota): no es grave, se usan los valores por defecto.
    }
  }
  return moved;
}
