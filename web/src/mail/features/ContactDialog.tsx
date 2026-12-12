// Create or edit a contact of the address book (also "Save contact" from a conversation).
import { useState } from "react";
import { Dialog } from "../../lib/ui";
import { errMsg } from "../../admin/common";
import { features, type Contact, type ContactInput } from "./featuresApi";
import { useT } from "./features.i18n";

/** One value per line (or comma), without empty ones. */
const lines = (s: string) =>
  s
    .split(/[\n,;]+/)
    .map((x) => x.trim())
    .filter(Boolean);

export function ContactDialog({
  contact,
  initial,
  onClose,
  onSaved,
}: {
  /** Contact being edited (absent: a new one). */
  contact?: Contact | null;
  /** Prefilled values for a new contact (e.g. a message's sender). */
  initial?: Partial<ContactInput>;
  onClose: () => void;
  onSaved: (c: Contact) => void;
}) {
  const t = useT();
  const base = contact ?? initial ?? {};
  const [name, setName] = useState(base.name ?? "");
  const [emails, setEmails] = useState((base.emails ?? []).join("\n"));
  const [phones, setPhones] = useState((base.phones ?? []).join("\n"));
  const [company, setCompany] = useState(base.company ?? "");
  const [notes, setNotes] = useState(base.notes ?? "");
  const [favorite, setFavorite] = useState(!!base.favorite);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);

  const save = async (e?: React.FormEvent) => {
    e?.preventDefault();
    const body: ContactInput = { name: name.trim(), emails: lines(emails), phones: lines(phones), company: company.trim(), notes, favorite };
    if (!body.name && !body.emails.length) return setErr(t("contacts.needNameOrEmail"));
    setBusy(true);
    setErr(null);
    try {
      const r = contact ? await features.updateContact(contact.id, body) : await features.createContact(body);
      onSaved(r.contact);
    } catch (e2) {
      setErr(errMsg(e2, t("contacts.saveFailed")));
      setBusy(false);
    }
  };

  return (
    <Dialog
      title={contact ? t("contacts.edit") : t("contacts.new")}
      onClose={onClose}
      width={480}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void save()}>
            {busy ? t("action.saving") : t("action.save")}
          </button>
        </>
      }
    >
      <form className="mset-form" onSubmit={(e) => void save(e)}>
        <label className="field">
          <span>{t("contacts.name")}</span>
          <input value={name} onChange={(e) => setName(e.target.value)} maxLength={200} autoComplete="off" />
        </label>
        <label className="field">
          <span>{t("contacts.emails")}</span>
          <textarea value={emails} onChange={(e) => setEmails(e.target.value)} rows={2} placeholder={t("contacts.emailsPlaceholder")} />
        </label>
        <label className="field">
          <span>{t("contacts.phones")}</span>
          <textarea value={phones} onChange={(e) => setPhones(e.target.value)} rows={2} placeholder={t("contacts.phonesPlaceholder")} />
        </label>
        <label className="field">
          <span>{t("contacts.company")}</span>
          <input value={company} onChange={(e) => setCompany(e.target.value)} maxLength={200} />
        </label>
        <label className="field">
          <span>{t("contacts.notes")}</span>
          <textarea value={notes} onChange={(e) => setNotes(e.target.value)} rows={3} maxLength={5000} />
        </label>
        <label className="mset-check">
          <input type="checkbox" checked={favorite} onChange={(e) => setFavorite(e.target.checked)} />
          <span>{t("contacts.favorite")}</span>
        </label>
        <button type="submit" hidden />
      </form>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}
