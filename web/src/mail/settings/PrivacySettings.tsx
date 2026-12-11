// Settings → Privacy: remote images, link confirmation and trusted senders.
import { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { useToast } from "../../lib/toast";
import { IconButton, Spinner } from "../../lib/ui";
import { privacyApi, type PrivacyPrefs, type RemoteImagesMode } from "../privacy/privacyApi";
import { Radios, SettingRow } from "./controls";
import { useT } from "./settings.i18n";
import "../privacy/privacy.css";

export function PrivacySettings() {
  const toast = useToast();
  const t = useT();
  const [prefs, setPrefs] = useState<PrivacyPrefs | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [status, setStatus] = useState("");
  const [address, setAddress] = useState("");

  useEffect(() => {
    privacyApi
      .prefs(true)
      .then(setPrefs)
      .catch((e) => setError(e instanceof Error ? e.message : t("error.loadSettings")));
  }, []);

  const run = async (f: () => Promise<PrivacyPrefs>, done = t("status.saved")) => {
    setStatus(t("status.saving"));
    try {
      setPrefs(await f());
      setStatus(done);
    } catch (e) {
      setStatus("");
      toast(e instanceof Error ? e.message : t("error.save"));
    }
  };

  if (error) return <p className="form-error">{error}</p>;
  if (!prefs) return <Spinner />;

  const add = (e: React.FormEvent) => {
    e.preventDefault();
    const a = address.trim();
    if (!a.includes("@")) return toast(t("privacy.needEmail"));
    void run(() => privacyApi.allowSender(a), t("privacy.added")).then(() => setAddress(""));
  };

  return (
    <div className="mset-section">
      <SettingRow
        title={t("privacy.images")}
        hint={t("privacy.imagesHint")}
        id="pv-s-images"
      >
        <Radios<RemoteImagesMode>
          name="remote_images"
          value={prefs.remote_images}
          options={[
            { value: "proxy", label: t("privacy.proxy"), hint: t("privacy.proxyHint") },
            { value: "ask", label: t("privacy.ask"), hint: t("privacy.askHint") },
            { value: "never", label: t("privacy.never"), hint: t("privacy.neverHint") },
          ]}
          onChange={(v) => void run(() => privacyApi.savePrefs({ remote_images: v }))}
        />
      </SettingRow>
      <SettingRow
        title={t("privacy.links")}
        hint={t("privacy.linksHint")}
        id="pv-s-links"
      >
        <Radios
          name="confirm_links"
          value={prefs.confirm_links ? "on" : "off"}
          options={[
            { value: "off", label: t("privacy.confirmSuspicious") },
            { value: "on", label: t("privacy.confirmAlways"), hint: t("privacy.confirmAlwaysHint", { domain: `<${t("privacy.domainWord")}>` }) },
          ]}
          onChange={(v) => void run(() => privacyApi.savePrefs({ confirm_links: v === "on" }))}
        />
      </SettingRow>
      <SettingRow
        title={t("privacy.senders")}
        hint={t("privacy.sendersHint")}
        id="pv-s-senders"
      >
        <div>
          {prefs.allowed_senders.length === 0 ? (
            <p className="muted small">{t("privacy.noSenders")}</p>
          ) : (
            <ul className="pv-senders">
              {prefs.allowed_senders.map((a) => (
                <li key={a}>
                  <span title={a}>{a}</span>
                  <IconButton label={t("privacy.removeAria", { address: a })} onClick={() => void run(() => privacyApi.removeSender(a), t("privacy.removed"))}>
                    <Trash2 size={16} />
                  </IconButton>
                </li>
              ))}
            </ul>
          )}
          <form className="pv-add-sender" onSubmit={add}>
            <input type="email" value={address} onChange={(e) => setAddress(e.target.value)} placeholder={t("privacy.senderPlaceholder")} aria-label={t("privacy.senderAria")} />
            <button type="submit" className="btn outline small">
              {t("action.add")}
            </button>
          </form>
        </div>
      </SettingRow>
      <p className="mset-status muted small" role="status" aria-live="polite">
        {status}
      </p>
    </div>
  );
}
