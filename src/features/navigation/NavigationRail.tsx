import { Bookmark, Library, RefreshCw, Settings } from "lucide-react";

type NavigationProps = {
  bookmarkCount: number;
  bookmarksOpen: boolean;
  onBookmarks: () => void;
  onLibrary: () => void;
  onSettings: () => void;
  onSync: () => void;
};

export function NavigationRail(props: NavigationProps) {
  return <aside className="library-rail" aria-label="主导航">
    <div className="brand" title="声笺"><span className="brand-mark">声</span><span>声笺</span></div>
    <nav>
      <button className="rail-button active" aria-label="书架" onClick={props.onLibrary}><Library size={20}/><span>书架</span></button>
      <button className={`rail-button ${props.bookmarksOpen ? "active" : ""}`} aria-label="书签" onClick={props.onBookmarks}><Bookmark size={20}/><span>书签</span><b>{props.bookmarkCount || ""}</b></button>
      <button className="rail-button" aria-label="同步" onClick={props.onSync}><RefreshCw size={20}/><span>同步</span></button>
    </nav>
    <button className="rail-button settings-button" onClick={props.onSettings} aria-label="设置"><Settings size={20}/><span>设置</span></button>
  </aside>;
}
