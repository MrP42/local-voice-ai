import React from "react";
import {
  BookOpen,
  Briefcase,
  Calendar,
  Camera,
  ChartColumn,
  Code,
  Coins,
  Folder,
  FolderOpen,
  Globe,
  GraduationCap,
  Heart,
  House,
  Landmark,
  Leaf,
  Lightbulb,
  Mic,
  Music,
  Rocket,
  Shield,
  Star,
  Target,
  Users,
  Wrench,
  Zap,
  type LucideIcon,
} from "lucide-react";
import {
  projektFarbe,
  useAussehen,
  type Aussehen,
} from "@/lib/projektAussehen";
import "./projektAussehen.css";

/** Wählbare Symbole; der Schlüssel wird gespeichert und darf sich nie ändern. */
export const PROJEKT_SYMBOLE: Record<string, LucideIcon> = {
  koffer: Briefcase,
  haus: House,
  gebaeude: Landmark,
  schule: GraduationCap,
  buch: BookOpen,
  idee: Lightbulb,
  diagramm: ChartColumn,
  ziel: Target,
  rakete: Rocket,
  werkzeug: Wrench,
  code: Code,
  energie: Zap,
  personen: Users,
  mikrofon: Mic,
  musik: Music,
  kamera: Camera,
  kalender: Calendar,
  geld: Coins,
  schild: Shield,
  welt: Globe,
  pflanze: Leaf,
  stern: Star,
  herz: Heart,
};

/** Hat das Projekt ein eigenes, hier bekanntes Symbol? */
export const eigenesSymbol = (symbol: string | null): LucideIcon | null =>
  symbol && Object.hasOwn(PROJEKT_SYMBOLE, symbol)
    ? PROJEKT_SYMBOLE[symbol]
    : null;

/**
 * Das Symbol eines Projekts, in allen Modulen gleich (lva#1418). Ohne eigene
 * Wahl ein Ordner in der automatischen Farbe. Nur Schmuck: der Name steht
 * immer daneben.
 */
export const ProjektSymbol: React.FC<{
  id: string;
  aussehen: Aussehen;
  /** Alte Ordnerfarbe (Gespräche), wenn am Projekt keine gewählt ist. */
  farbeRueckfall?: string | null;
  offen?: boolean;
  size?: number;
}> = ({ id, aussehen, farbeRueckfall, offen = false, size = 16 }) => {
  const { symbol, farbe } = useAussehen(id, aussehen);
  const Icon = eigenesSymbol(symbol) ?? (offen ? FolderOpen : Folder);
  return (
    <Icon
      width={size}
      height={size}
      aria-hidden="true"
      className="shrink-0"
      data-testid="project-color"
      style={{ color: projektFarbe(id, farbe, farbeRueckfall) }}
    />
  );
};
