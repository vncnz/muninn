import { MouseEvent, ReactNode, useEffect, useRef, useState } from "react";
import classes from "./ContextMenu.module.scss";

export type ContextMenuItem = {
    label: string;
    onSelect: () => void | Promise<void>;
    destructive?: boolean;
};

export function ContextMenu({
    children,
    items
}: {
    children: ReactNode;
    items: ContextMenuItem[];
}) {
    const [position, setPosition] = useState<{ x: number; y: number } | null>(null);
    const [error, setError] = useState<string | null>(null);
    const containerRef = useRef<HTMLDivElement>(null);
    const menuRef = useRef<HTMLDivElement>(null);

    useEffect(() => {
        if (!position) return;

        const closeOnOutsideClick = (event: PointerEvent) => {
            if (!containerRef.current?.contains(event.target as Node)) {
                setPosition(null);
                setError(null);
            }
        };
        const closeOnEscape = (event: KeyboardEvent) => {
            if (event.key === "Escape") {
                setPosition(null);
                setError(null);
            }
        };

        document.addEventListener("pointerdown", closeOnOutsideClick);
        document.addEventListener("keydown", closeOnEscape);
        menuRef.current?.querySelector<HTMLButtonElement>("button")?.focus();

        return () => {
            document.removeEventListener("pointerdown", closeOnOutsideClick);
            document.removeEventListener("keydown", closeOnEscape);
        };
    }, [position]);

    useEffect(() => {
        if (!position || !menuRef.current) return;
        const bounds = menuRef.current.getBoundingClientRect();
        const x = Math.max(0, Math.min(position.x, window.innerWidth - bounds.width));
        const y = Math.max(0, Math.min(position.y, window.innerHeight - bounds.height));
        if (x !== position.x || y !== position.y) {
            setPosition({ x: Math.max(0, x), y: Math.max(0, y) });
        }
    }, [position]);

    const openMenu = (event: MouseEvent<HTMLDivElement>) => {
        event.preventDefault();
        setError(null);
        setPosition({ x: event.clientX, y: event.clientY });
    };

    const selectItem = async (item: ContextMenuItem) => {
        try {
            await item.onSelect();
            setPosition(null);
            setError(null);
        } catch (reason) {
            setError(reason instanceof Error ? reason.message : String(reason));
        }
    };

    return (
        <div ref={containerRef} className={classes.contextMenuTarget} onContextMenu={openMenu}>
            {children}
            {position && (
                <div
                    ref={menuRef}
                    className={classes.menu}
                    role="menu"
                    style={{ left: position.x, top: position.y }}
                >
                    {items.map((item) => (
                        <button
                            key={item.label}
                            type="button"
                            role="menuitem"
                            className={item.destructive ? classes.destructive : undefined}
                            onClick={() => void selectItem(item)}
                        >
                            {item.label}
                        </button>
                    ))}
                    {error && <div className={classes.error} role="alert">{error}</div>}
                </div>
            )}
        </div>
    );
}
