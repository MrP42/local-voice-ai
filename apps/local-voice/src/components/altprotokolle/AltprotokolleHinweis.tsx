import { TriangleAlert } from "lucide-react";
import { useTranslation } from "react-i18next";
import {
  altprotokolleVerwalten,
  nurLaeufe,
  unentschieden,
  useAltprotokolle,
} from "@/lib/altprotokolle";
import { Button } from "../ui/Button";

/** Bleibt auf jeder Seite stehen, bis über alle alten Protokolle entschieden ist
 *  (lva#1412). „Später entscheiden“ blendet nur die Nachfrage aus, nicht ihn. */
export const AltprotokolleHinweis: React.FC = () => {
  const { t } = useTranslation();
  const { stand } = useAltprotokolle();
  const offene = unentschieden(stand);
  const anzahl = offene.length;
  if (anzahl === 0) return null;
  return (
    <div
      role="status"
      data-testid="altprotokolle-hinweis"
      className="flex shrink-0 flex-wrap items-center gap-x-3 gap-y-1 bg-yellow-500/10 px-4 py-1.5 text-sm"
    >
      <TriangleAlert
        className="h-4 w-4 shrink-0 text-yellow-600"
        aria-hidden="true"
      />
      <span className="min-w-0 flex-1 basis-48">
        {t(
          nurLaeufe(offene)
            ? "altprotokolle.laeufe.hinweis"
            : "altprotokolle.hinweis",
          { count: anzahl },
        )}
      </span>
      <Button
        variant="secondary"
        size="sm"
        onClick={() => altprotokolleVerwalten(true)}
      >
        {t("altprotokolle.entscheiden")}
      </Button>
    </div>
  );
};
