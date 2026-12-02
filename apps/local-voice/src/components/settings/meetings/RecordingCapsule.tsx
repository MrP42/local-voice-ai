import { createContext, useContext } from "react";
import { createPortal } from "react-dom";

/** Fester Knoten im schwebenden Dock; ein Breitenwechsel erhaelt den Fokus. */
export const RecordingCapsuleSlot = createContext<HTMLElement | null>(null);

export const RecordingCapsule: React.FC<{ children: React.ReactNode }> = ({
  children,
}) => {
  const slot = useContext(RecordingCapsuleSlot);
  return slot ? createPortal(children, slot) : children;
};
