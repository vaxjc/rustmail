// Settings → General → Push notifications: subscribes this browser (service worker + VAPID) and
// lists the user's other subscribed devices.
import "./push.css";
import { useEffect, useState } from "react";
import { Trash2 } from "lucide-react";
import { useToast } from "../../lib/toast";
import { Radios, SettingRow } from "./controls";
import { currentSubscription, disablePush, enablePush, myPushId, pushApi, pushSupported, type PushDevice } from "./push";
import { useT } from "./push.i18n";

export function PushSettings() {
  const t = useT();
  const toast = useToast();
  const supported = pushSupported();
  const [on, setOn] = useState(false);
  const [mine, setMine] = useState<string | null>(null);
  const [devices, setDevices] = useState<PushDevice[]>([]);
  const [busy, setBusy] = useState(false);
  const [note, setNote] = useState<string | null>(null);

  const load = async () => {
    const sub = await currentSubscription().catch(() => null);
    setOn(!!sub && Notification.permission === "granted");
    setMine(sub?.endpoint ?? null);
    const r = await pushApi.list().catch(() => null);
    if (r) setDevices(r.subscriptions);
  };

  useEffect(() => {
    if (supported) void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const toggle = async (want: boolean) => {
    setBusy(true);
    setNote(null);
    try {
      if (want) {
        if ((await enablePush()) === "denied") setNote(t("push.denied"));
      } else {
        await disablePush();
      }
    } catch {
      setNote(t("push.failed"));
    } finally {
      await load();
      setBusy(false);
    }
  };

  const test = async () => {
    const r = await pushApi.test().catch(() => null);
    toast(r && r.sent > 0 ? t("push.testSent") : t("push.testNone"));
  };

  const remove = async (d: PushDevice) => {
    await pushApi.remove(d.id).catch(() => undefined);
    toast(t("push.removed"));
    await load();
  };

  const thisId = on && mine ? myPushId() : null;

  return (
    <SettingRow title={t("push.title")} hint={t("push.hint")} id="mset-g-push">
      {!supported ? (
        <p className="mset-note">{t("push.unsupported")}</p>
      ) : (
        <>
          <fieldset className="mset-fieldset" disabled={busy}>
            <Radios
              name="web_push"
              value={on ? "on" : "off"}
              options={[
                { value: "on", label: t("push.on") },
                { value: "off", label: t("push.off") },
              ]}
              onChange={(v) => void toggle(v === "on")}
            />
          </fieldset>
          {note && (
            <p className="mset-note warn" role="alert">
              {note}
            </p>
          )}
          {devices.length > 0 && (
            <div className="push-devices">
              <div className="muted small">{t("push.devices")}</div>
              <ul>
                {devices.map((d) => (
                  <li key={d.id}>
                    <span className="push-device-name">
                      {d.label || "—"}
                      {d.id === thisId ? <span className="muted small"> · {t("push.thisDevice")}</span> : null}
                    </span>
                    <button type="button" className="icon-btn" aria-label={t("push.remove", { name: d.label || "—" })} title={t("push.remove", { name: d.label || "—" })} onClick={() => void remove(d)}>
                      <Trash2 size={16} />
                    </button>
                  </li>
                ))}
              </ul>
              <button type="button" className="btn outline small" onClick={() => void test()}>
                {t("push.test")}
              </button>
            </div>
          )}
        </>
      )}
    </SettingRow>
  );
}
