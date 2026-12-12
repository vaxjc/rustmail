// "Contacts" tab of mail settings: the address book (search, create, edit, delete, favorites)
// and import/export as vCard or CSV.
import { useEffect, useRef, useState } from "react";
import { BookUser, Download, Pencil, Plus, Star, Trash2, Upload } from "lucide-react";
import { useToast } from "../../lib/toast";
import { Avatar, IconButton } from "../../lib/ui";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { ContactDialog } from "./ContactDialog";
import { features, type Contact } from "./featuresApi";
import { useT } from "./features.i18n";
import "./features.css";

export function ContactsSettings() {
  const t = useT();
  const toast = useToast();
  const [q, setQ] = useState("");
  const [query, setQuery] = useState("");
  const list = useApi(() => features.contacts(query), [query]);
  const [editing, setEditing] = useState<Contact | "new" | null>(null);
  const [deleting, setDeleting] = useState<Contact | null>(null);
  const [importing, setImporting] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);

  // Search as you type (debounced).
  useEffect(() => {
    const h = window.setTimeout(() => setQuery(q.trim()), 250);
    return () => window.clearTimeout(h);
  }, [q]);

  const onFile = async (f: File | undefined) => {
    if (!f) return;
    setImporting(true);
    try {
      const r = await features.importContacts(f);
      toast(t("contacts.imported", { count: r.imported, duplicates: r.duplicates, skipped: r.skipped }));
      void list.reload();
    } catch (e) {
      toast(errMsg(e, t("contacts.importFailed")));
    } finally {
      setImporting(false);
      if (fileRef.current) fileRef.current.value = "";
    }
  };

  const toggleFavorite = async (c: Contact) => {
    try {
      await features.updateContact(c.id, { favorite: !c.favorite });
      void list.reload();
    } catch (e) {
      toast(errMsg(e));
    }
  };

  const contacts = list.data?.contacts ?? [];
  return (
    <div className="mset-section">
      <div className="mset-section-head">
        <div>
          <h2>{t("contacts.title")}</h2>
          <p className="muted small">{t("contacts.lead")}</p>
        </div>
        <button type="button" className="btn primary" onClick={() => setEditing("new")}>
          <Plus size={16} /> {t("contacts.new")}
        </button>
      </div>
      <div className="mft-toolbar">
        <input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("contacts.search")} aria-label={t("contacts.search")} />
        <div className="mft-toolbar-buttons">
          <button type="button" className="btn outline" disabled={importing} onClick={() => fileRef.current?.click()}>
            <Upload size={16} /> {importing ? t("contacts.importing") : t("contacts.import")}
          </button>
          <a className="btn outline" href={features.exportUrl("vcard")} download>
            <Download size={16} /> vCard
          </a>
          <a className="btn outline" href={features.exportUrl("csv")} download>
            <Download size={16} /> CSV
          </a>
        </div>
        <input
          ref={fileRef}
          type="file"
          hidden
          accept=".vcf,.vcard,.csv,text/vcard,text/csv"
          onChange={(e) => void onFile(e.target.files?.[0])}
          aria-label={t("contacts.import")}
        />
      </div>
      <p className="muted small">{t("contacts.importHint")}</p>
      {list.error && <ErrorBox error={list.error} onRetry={() => void list.reload()} />}
      {list.loading && !list.data ? (
        <Loading />
      ) : contacts.length === 0 ? (
        <EmptyState icon={<BookUser size={28} />} title={query ? t("contacts.noResults") : t("contacts.emptyTitle")}>
          {query ? null : t("contacts.emptyText")}
        </EmptyState>
      ) : (
        <ul className="mset-list" aria-label={t("contacts.listAria")}>
          {contacts.map((c) => (
            <li key={c.id} className="mset-list-row mft-contact">
              <Avatar name={c.name || c.emails[0] || "?"} email={c.emails[0] ?? null} size={32} />
              <div className="mft-contact-text">
                <div className="mset-ellipsis">
                  <strong>{c.name || c.emails[0]}</strong>
                  {c.company && <span className="muted small"> · {c.company}</span>}
                </div>
                <div className="muted small mset-ellipsis">{[...c.emails, ...c.phones].join(" · ")}</div>
              </div>
              <div className="mset-list-actions">
                <IconButton label={c.favorite ? t("contacts.unfavorite") : t("contacts.makeFavorite")} active={c.favorite} onClick={() => void toggleFavorite(c)}>
                  <Star size={18} fill={c.favorite ? "currentColor" : "none"} />
                </IconButton>
                <IconButton label={t("contacts.editAria", { name: c.name || c.emails[0] })} onClick={() => setEditing(c)}>
                  <Pencil size={18} />
                </IconButton>
                <IconButton label={t("contacts.deleteAria", { name: c.name || c.emails[0] })} onClick={() => setDeleting(c)}>
                  <Trash2 size={18} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
      )}
      {editing && (
        <ContactDialog
          contact={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={() => {
            toast(editing === "new" ? t("contacts.created") : t("contacts.saved"));
            setEditing(null);
            void list.reload();
          }}
        />
      )}
      {deleting && (
        <ConfirmDialog
          title={t("contacts.deleteTitle")}
          confirmLabel={t("action.delete")}
          danger
          onClose={() => setDeleting(null)}
          onConfirm={async () => {
            await features.deleteContact(deleting.id);
            toast(t("contacts.deleted"));
            void list.reload();
          }}
        >
          <p>{t("contacts.deleteConfirm", { name: deleting.name || deleting.emails[0] })}</p>
        </ConfirmDialog>
      )}
    </div>
  );
}
