import { useEffect, useState } from "react";

export type AdaptiveLayout = "phone" | "tablet" | "tablet-wide";

export function layoutForWidth(width: number): AdaptiveLayout {
  if (width < 600) return "phone";
  if (width < 840) return "tablet";
  return "tablet-wide";
}

export function useAdaptiveLayout(): AdaptiveLayout {
  const [layout, setLayout] = useState(() => layoutForWidth(window.innerWidth));

  useEffect(() => {
    const update = () => setLayout(layoutForWidth(window.innerWidth));
    window.addEventListener("resize", update);
    return () => window.removeEventListener("resize", update);
  }, []);

  return layout;
}
