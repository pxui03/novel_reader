import { Bookmark, Library, RefreshCw, Settings } from "lucide-react";

type BottomNavigationProps = {
  bookmarksOpen: boolean;
  onBookmarks: () => void;
  onLibrary: () => void;
  onSettings: () => void;
  onSync: () => void;
};

export function BottomNavigation(props: BottomNavigationProps) {
  return <nav className="mobile-bottom-nav" aria-label="主导航">
    <button className="active" onClick={props.onLibrary}><Library/><span>书架</span></button>
    <button className={props.bookmarksOpen ? "active" : ""} onClick={props.onBookmarks}><Bookmark/><span>书签</span></button>
    <button onClick={props.onSync}><RefreshCw/><span>同步</span></button>
    <button onClick={props.onSettings}><Settings/><span>设置</span></button>
  </nav>;
}
