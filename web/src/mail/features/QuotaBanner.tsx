// Notice above the mail list when the mailbox is close to (≥ 90 %) or over its storage quota.
import { useState } from "react";
import { Link } from "react-router-dom";
import { HardDrive } from "lucide-react";
import { useApi } from "../../admin/common";
import { getLocale } from "../../lib/i18n";
import { features, fmtBytes } from "./featuresApi";
import { useT } from "./features.i18n";
import "./features.css";

export function QuotaBanner() {
  const t = useT();
  const { data } = useApi(() => features.quota().catch(() => null), []);
  const [hidden, setHidden] = useState(false);
  if (!data || data.level === "ok" || data.quota === null || hidden) return null;
  const full = data.level === "full";
  return (
    <div className={`mset-banner mft-banner ${data.level}`} role={full ? "alert" : "status"}>
      <HardDrive size={18} aria-hidden="true" />
      <span className="mset-banner-text">
        {full
          ? t("quota.bannerFull", { quota: fmtBytes(data.quota, getLocale()) })
          : t("quota.bannerWarning", { percent: Math.round(data.percent ?? 0), quota: fmtBytes(data.quota, getLocale()) })}
      </span>
      <span className="mset-banner-actions">
        <Link to="/mail/settings/almacenamiento" className="btn text small">
          {t("quota.manage")}
        </Link>
        {!full && (
          <button type="button" className="btn text small" onClick={() => setHidden(true)}>
            {t("action.close")}
          </button>
        )}
      </span>
    </div>
  );
}
