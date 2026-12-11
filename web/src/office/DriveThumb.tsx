// Miniatura de un documento de RustMail en Drive: el principio de su texto sobre una «hoja».
// Las peticiones se agrupan (una por tanda de miniaturas visibles) y se guardan en memoria.
import { useEffect, useState } from "react";
import { officeApi } from "./officeApi";
import { KINDS, isOfficeKind } from "./kinds";
import "./dthumb.css";

const cache = new Map<string, string>();
let queue: { id: string; done: (t: string) => void }[] = [];
let timer: number | null = null;

function fetchPreview(key: string, id: string): Promise<string> {
  if (cache.has(key)) return Promise.resolve(cache.get(key)!);
  return new Promise((resolve) => {
    queue.push({ id, done: resolve });
    if (timer) return;
    timer = window.setTimeout(() => {
      const batch = queue;
      queue = [];
      timer = null;
      const ids = [...new Set(batch.map((b) => b.id))].slice(0, 60);
      officeApi.previews(ids).then(
        (r) => batch.forEach((b) => b.done(r.previews[b.id] ?? "")),
        () => batch.forEach((b) => b.done("")),
      );
    }, 60);
  }).then((t) => {
    cache.set(key, t as string);
    return t as string;
  });
}

export function OfficeThumb({ item }: { item: { id: string; kind: string; version: number } }) {
  const key = `${item.id}:${item.version}`;
  const [text, setText] = useState(cache.get(key) ?? null);
  useEffect(() => {
    let live = true;
    void fetchPreview(key, item.id).then((t) => live && setText(t));
    return () => {
      live = false;
    };
  }, [key, item.id]);
  const info = isOfficeKind(item.kind) ? KINDS[item.kind] : null;
  return (
    <span className="ofc-dthumb" style={{ borderTopColor: info?.color }}>
      {text ? <span className="ofc-dthumb-text">{text}</span> : <span className="ofc-dthumb-icon" style={{ color: info?.color }}>{info?.icon(44)}</span>}
    </span>
  );
}
