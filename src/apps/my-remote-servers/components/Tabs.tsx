import type { KeyboardEvent, ReactNode } from "react";

export interface TabItem {
  id: string;
  label: string;
  content: ReactNode;
  group?: string;
  requiresSession?: boolean;
  keepMounted?: boolean;
}

interface TabsProps {
  tabs: TabItem[];
  active: string;
  onChange: (id: string) => void;
  label: string;
  connected: boolean;
}

export function Tabs({ tabs, active, onChange, label, connected }: TabsProps) {
  const current = tabs.find((tab) => tab.id === active) ?? tabs[0];
  const focusTab = (index: number) => {
    const next = tabs[(index + tabs.length) % tabs.length];
    onChange(next.id);
    document.getElementById(`remote-tab-${next.id}`)?.focus();
  };
  const onKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    const index = tabs.findIndex((tab) => tab.id === current.id);
    switch (event.key) {
      case "ArrowRight":
        event.preventDefault();
        focusTab(index + 1);
        break;
      case "ArrowLeft":
        event.preventDefault();
        focusTab(index - 1);
        break;
      case "Home":
        event.preventDefault();
        focusTab(0);
        break;
      case "End":
        event.preventDefault();
        focusTab(tabs.length - 1);
        break;
      default:
        break;
    }
  };

  const groups: { label?: string; tabs: TabItem[] }[] = [];
  for (const tab of tabs) {
    const last = groups[groups.length - 1];
    if (last && last.label === tab.group) last.tabs.push(tab);
    else groups.push({ label: tab.group, tabs: [tab] });
  }

  return (
    <div className="remote-tabs-host">
      <div className="remote-tabs" role="tablist" aria-label={label} onKeyDown={onKeyDown}>
        {groups.map((group, groupIndex) => (
          <div className="remote-tabs__group" role="presentation" key={group.label ?? groupIndex}>
            {group.label && (
              <span className="remote-tabs__group-label" aria-hidden="true">
                {group.label}
              </span>
            )}
            {group.tabs.map((tab) => {
              const needsConnection = Boolean(tab.requiresSession && !connected);
              return (
                <button
                  key={tab.id}
                  id={`remote-tab-${tab.id}`}
                  type="button"
                  role="tab"
                  className="remote-tabs__tab"
                  data-locked={needsConnection ? "true" : undefined}
                  aria-selected={tab.id === current.id}
                  aria-controls={tab.id === current.id || tab.keepMounted ? `remote-panel-${tab.id}` : undefined}
                  tabIndex={tab.id === current.id ? 0 : -1}
                  onClick={() => onChange(tab.id)}
                >
                  {tab.label}
                </button>
              );
            })}
          </div>
        ))}
      </div>
      <div className="remote-tab-pages">
        {tabs.map((tab) => {
          const selected = tab.id === current.id;
          if (!selected && !tab.keepMounted) return null;
          return (
            <div
              key={tab.id}
              id={`remote-panel-${tab.id}`}
              role="tabpanel"
              aria-labelledby={`remote-tab-${tab.id}`}
              className="remote-tab-page"
              hidden={!selected}
              tabIndex={selected ? 0 : -1}
            >
              {tab.content}
            </div>
          );
        })}
      </div>
    </div>
  );
}
