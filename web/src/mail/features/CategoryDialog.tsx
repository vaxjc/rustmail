// Moving conversations between Inbox tabs (Primary, Promotions, Notifications), optionally for
// every future message from the same senders; and the list of senders with a fixed tab.
import { useState } from "react";
import { Dialog } from "../../lib/ui";
import { useToast } from "../../lib/toast";
import { ErrorBox, Loading, errMsg, useApi } from "../../admin/common";
import { features, type InboxCategory } from "./featuresApi";
import { useT } from "./features.i18n";
import "./features.css";

const CATEGORIES: InboxCategory[] = ["primary", "promotions", "notifications"];

export function CategoryDialog({ threadIds, onClose, onDone }: { threadIds: string[]; onClose: () => void; onDone: () => void }) {
  const t = useT();
  const toast = useToast();
  const [cat, setCat] = useState<InboxCategory>("primary");
  const [remember, setRemember] = useState(false);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  const go = async () => {
    setBusy(true);
    setErr(null);
    try {
      const r = await features.setCategory(threadIds, cat, remember);
      toast(
        r.senders.length
          ? t("category.movedRemember", { tab: t(`category.${cat}`), count: r.senders.length })
          : t("category.moved", { tab: t(`category.${cat}`), count: r.updated }),
      );
      onDone();
    } catch (e) {
      setErr(errMsg(e, t("category.failed")));
      setBusy(false);
    }
  };
  return (
    <Dialog
      title={t("category.title")}
      onClose={onClose}
      width={420}
      footer={
        <>
          <button type="button" className="btn text" onClick={onClose}>
            {t("action.cancel")}
          </button>
          <button type="button" className="btn primary" disabled={busy} onClick={() => void go()}>
            {t("category.move")}
          </button>
        </>
      }
    >
      <div className="mset-form" role="radiogroup" aria-label={t("category.title")}>
        {CATEGORIES.map((c) => (
          <label key={c} className="mset-check">
            <input type="radio" name="mft-category" checked={cat === c} onChange={() => setCat(c)} />
            <span>{t(`category.${c}`)}</span>
          </label>
        ))}
        <label className="mset-check mset-apply">
          <input type="checkbox" checked={remember} onChange={(e) => setRemember(e.target.checked)} />
          <span>{t("category.remember")}</span>
        </label>
      </div>
      {err && (
        <p className="form-error" role="alert">
          {err}
        </p>
      )}
    </Dialog>
  );
}

/** Settings → Inbox: senders whose mail always goes to a chosen tab. */
export function SenderCategoriesSection() {
  const t = useT();
  const toast = useToast();
  const { data, error, loading, reload } = useApi(() => features.senderCategories(), []);
  const list = data?.senders ?? [];
  const remove = async (address: string) => {
    try {
      await features.deleteSenderCategory(address);
      toast(t("category.senderRemoved", { address }));
      void reload();
    } catch (e) {
      toast(errMsg(e));
    }
  };
  return (
    <div className="mset-subsection">
      <h2>{t("category.sendersTitle")}</h2>
      <p className="muted small">{t("category.sendersLead")}</p>
      {error && <ErrorBox error={error} onRetry={() => void reload()} />}
      {loading && !data ? (
        <Loading />
      ) : list.length === 0 ? (
        <p className="muted small mset-empty-line">{t("category.sendersEmpty")}</p>
      ) : (
        <ul className="mset-list" aria-label={t("category.sendersTitle")}>
          {list.map((s) => (
            <li key={s.address} className="mset-list-row">
              <span className="mset-ellipsis">{s.address}</span>
              <span className="mset-chip">{t(`category.${s.category}`)}</span>
              <button type="button" className="btn text small" onClick={() => void remove(s.address)}>
                {t("category.automatic")}
              </button>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
