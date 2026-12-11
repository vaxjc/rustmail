import { Dialog } from "../lib/ui";
import { useT, type MailKey } from "./i18n";

type Key = MailKey | "word.actions" | "action.search" | "action.delete";

// Descriptions are catalogue keys, translated when rendering.
const GROUPS: { title: Key; keys: [string, Key][] }[] = [
  {
    title: "keys.navigation",
    keys: [
      ["j / k", "keys.olderNewer"],
      ["o / Enter", "keys.open"],
      ["u", "keys.backToList"],
      ["/", "action.search"],
      ["?", "keys.show"],
    ],
  },
  {
    title: "word.actions",
    keys: [
      ["c", "nav.compose"],
      ["r", "act.reply"],
      ["a", "act.replyAll"],
      ["f", "act.forward"],
      ["e", "act.archive"],
      ["#", "action.delete"],
      ["s", "act.star"],
      ["x", "act.selectConversation"],
      ["Shift + i", "act.markRead"],
      ["Shift + u", "act.markUnread"],
      ["Ctrl/⌘ + Enter", "keys.send"],
    ],
  },
];

export function ShortcutsHelp({ onClose }: { onClose: () => void }) {
  const t = useT();
  return (
    <Dialog title={t("keys.title")} onClose={onClose} width={640}>
      <div className="shortcuts">
        {GROUPS.map((g) => (
          <section key={g.title}>
            <h3>{t(g.title)}</h3>
            <dl>
              {g.keys.map(([k, d]) => (
                <div key={k} className="shortcut-row">
                  <dt>
                    <kbd>{k}</kbd>
                  </dt>
                  <dd>{t(d)}</dd>
                </div>
              ))}
            </dl>
          </section>
        ))}
      </div>
    </Dialog>
  );
}
