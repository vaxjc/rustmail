// Contacts (/contacts): the address book as its own page, reachable from the app switcher and the
// mail sidebar. Search, favorites, import/export as vCard or CSV; creating and editing in a dialog.
import { useEffect, useRef, useState } from "react";
import { useSearchParams } from "react-router-dom";
import { BookUser, Download, Pencil, Star, Trash2, Upload, UserPlus, Users } from "lucide-react";
import { AppShell } from "../../shell/AppShell";
import { useToast } from "../../lib/toast";
import { Avatar, IconButton } from "../../lib/ui";
import { ConfirmDialog, EmptyState, ErrorBox, Loading, errMsg, usePageTitle, useApi } from "../../admin/common";
import { ContactDialog } from "./ContactDialog";
import { features, type Contact } from "./featuresApi";
import { useT } from "./features.i18n";
import "./features.css";

export function ContactsPage() {
  const t = useT();
  const toast = useToast();
  const [params, setParams] = useSearchParams();
  const favorites = params.get("v") === "favoritos";
  const [q, setQ] = useState("");
  const [query, setQuery] = useState("");
  // Everything once (up to 10,000): counts in the sidebar, search and favorites filter locally on top.
  const list = useApi(() => features.contacts(query), [query]);
  const all = useApi(() => features.contacts(), []);
  const [editing, setEditing] = useState<Contact | "new" | null>(null);
  const [deleting, setDeleting] = useState<Contact | null>(null);
  const [importing, setImporting] = useState(false);
  const fileRef = useRef<HTMLInputElement>(null);
  usePageTitle(t("contacts.title"), null);

  // Search as you type (debounced).
  useEffect(() => {
    const h = window.setTimeout(() => setQuery(q.trim()), 250);
    return () => window.clearTimeout(h);
  }, [q]);

  const reload = () => {
    void list.reload();
    void all.reload();
  };

  const onFile = async (f: File | undefined) => {
    if (!f) return;
    setImporting(true);
    try {
      const r = await features.importContacts(f);
      toast(t("contacts.imported", { count: r.imported, duplicates: r.duplicates, skipped: r.skipped }));
      reload();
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
      reload();
    } catch (e) {
      toast(errMsg(e));
    }
  };

  const total = all.data?.contacts.length ?? 0;
  const favCount = all.data?.contacts.filter((c) => c.favorite).length ?? 0;
  const contacts = (list.data?.contacts ?? []).filter((c) => !favorites || c.favorite);
  const show = (v: "all" | "favorites") => setParams(v === "favorites" ? { v: "favoritos" } : {}, { replace: true });
  const label = (c: Contact) => c.name || c.emails[0] || "?";

  const sidebar = (
    <>
      <button type="button" className="compose-btn" onClick={() => setEditing("new")}>
        <UserPlus size={20} /> <span className="label-text">{t("contacts.new")}</span>
      </button>
      <ul className="nav-list">
        <li>
          <button type="button" className={`nav-item mft-nav${!favorites ? " active" : ""}`} aria-current={!favorites ? "page" : undefined} onClick={() => show("all")}>
            <Users size={18} />
            <span className="label-text">{t("contacts.all")}</span>
            {total > 0 && <span className="nav-count">{total}</span>}
          </button>
        </li>
        <li>
          <button type="button" className={`nav-item mft-nav${favorites ? " active" : ""}`} aria-current={favorites ? "page" : undefined} onClick={() => show("favorites")}>
            <Star size={18} />
            <span className="label-text">{t("contacts.favorites")}</span>
            {favCount > 0 && <span className="nav-count">{favCount}</span>}
          </button>
        </li>
      </ul>
    </>
  );

  return (
    <AppShell app="contacts" sidebar={sidebar}>
      <button type="button" className="fab" aria-label={t("contacts.new")} onClick={() => setEditing("new")}>
        <UserPlus size={22} />
      </button>
      <div className="mft-page">
        <div className="mft-page-head">
          <div className="mft-page-title">
            <h1>{favorites ? t("contacts.favorites") : t("contacts.title")}</h1>
            <p className="muted small">{t("contacts.lead")}</p>
          </div>
          <div className="mft-toolbar-buttons">
            <button type="button" className="btn outline" disabled={importing} onClick={() => fileRef.current?.click()} title={t("contacts.importHint")}>
              <Upload size={16} /> {importing ? t("contacts.importing") : t("contacts.import")}
            </button>
            <a className="btn outline" href={features.exportUrl("vcard")} download title={t("contacts.exportVcard")}>
              <Download size={16} /> vCard
            </a>
            <a className="btn outline" href={features.exportUrl("csv")} download title={t("contacts.exportCsv")}>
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
        <div className="mft-search">
          <input type="search" value={q} onChange={(e) => setQ(e.target.value)} placeholder={t("contacts.search")} aria-label={t("contacts.search")} />
        </div>
        <div className="mft-page-body">
          {list.error && <ErrorBox error={list.error} onRetry={() => void list.reload()} />}
          {list.loading && !list.data ? (
            <Loading />
          ) : contacts.length === 0 ? (
            <EmptyState icon={<BookUser size={28} />} title={query ? t("contacts.noResults") : favorites ? t("contacts.noFavorites") : t("contacts.emptyTitle")}>
              {query ? null : favorites ? t("contacts.noFavoritesText") : t("contacts.emptyText")}
            </EmptyState>
          ) : (
            <ul className="mft-contacts" aria-label={t("contacts.listAria")}>
              {contacts.map((c) => (
                <li key={c.id} className="mft-contact">
                  <button type="button" className="mft-contact-open" onClick={() => setEditing(c)} aria-label={t("contacts.editAria", { name: label(c) })}>
                    <Avatar name={label(c)} email={c.emails[0] ?? null} size={36} />
                    <span className="mft-contact-text">
                      <span className="mft-contact-name">
                        {label(c)}
                        {c.company && <span className="muted small"> · {c.company}</span>}
                      </span>
                      <span className="muted small mft-contact-sub">{[...c.emails, ...c.phones].join(" · ") || t("contacts.noDetails")}</span>
                    </span>
                  </button>
                  <div className="mft-contact-actions">
                    <IconButton label={c.favorite ? t("contacts.unfavorite") : t("contacts.makeFavorite")} active={c.favorite} onClick={() => void toggleFavorite(c)}>
                      <Star size={18} fill={c.favorite ? "currentColor" : "none"} />
                    </IconButton>
                    <IconButton label={t("contacts.editAria", { name: label(c) })} className="mft-hide-mobile" onClick={() => setEditing(c)}>
                      <Pencil size={18} />
                    </IconButton>
                    <IconButton label={t("contacts.deleteAria", { name: label(c) })} onClick={() => setDeleting(c)}>
                      <Trash2 size={18} />
                    </IconButton>
                  </div>
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
      {editing && (
        <ContactDialog
          contact={editing === "new" ? null : editing}
          initial={editing === "new" && favorites ? { favorite: true } : undefined}
          onClose={() => setEditing(null)}
          onSaved={() => {
            toast(editing === "new" ? t("contacts.created") : t("contacts.saved"));
            setEditing(null);
            reload();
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
            reload();
          }}
        >
          <p>{t("contacts.deleteConfirm", { name: label(deleting) })}</p>
        </ConfirmDialog>
      )}
    </AppShell>
  );
}
