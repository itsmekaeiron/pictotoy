import { create } from "zustand";

export type QueueItem = {
  id: string;
  file: File;
  previewUrl: string;
};

type WorkspaceStore = {
  items: QueueItem[];
  selectedId: string | null;
  addFiles: (files: File[]) => void;
  removeItem: (id: string) => void;
  selectItem: (id: string | null) => void;
};

function fileKey(file: File) {
  return `${file.name}:${file.size}:${file.lastModified}`;
}

export const useWorkspaceStore = create<WorkspaceStore>((set, get) => ({
  items: [],
  selectedId: null,
  addFiles: (files) => {
    const knownFiles = new Set(get().items.map(({ file }) => fileKey(file)));
    const additions: QueueItem[] = [];

    for (const file of files) {
      if (!file.type.startsWith("image/") || knownFiles.has(fileKey(file))) continue;
      knownFiles.add(fileKey(file));
      additions.push({
        id: crypto.randomUUID(),
        file,
        previewUrl: URL.createObjectURL(file),
      });
    }

    if (additions.length === 0) return;
    set((state) => ({
      items: [...state.items, ...additions],
      selectedId: state.selectedId ?? additions[0].id,
    }));
  },
  removeItem: (id) => {
    const item = get().items.find((queued) => queued.id === id);
    if (!item) return;

    URL.revokeObjectURL(item.previewUrl);
    set((state) => {
      const items = state.items.filter((queued) => queued.id !== id);
      return {
        items,
        selectedId: state.selectedId === id ? items[0]?.id ?? null : state.selectedId,
      };
    });
  },
  selectItem: (selectedId) => set({ selectedId }),
}));
