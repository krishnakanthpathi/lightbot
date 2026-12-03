export type DiffLineKind = 'context' | 'add' | 'del';

export interface DiffLine {
  kind: DiffLineKind;
  old_line?: number;
  new_line?: number;
  text: string;
}

export type DiffSegment =
  | {
      kind: 'hunk';
      lines: DiffLine[];
    }
  | {
      kind: 'gap';
      hidden_count: number;
      start_old_line: number;
      start_new_line: number;
      lines: string[];
      truncated?: boolean;
    };

export interface FileChangeEntry {
  path: string;
  action: string;
  added: number;
  deleted: number;
  segments: DiffSegment[];
}

export interface TurnFileChanges {
  files: FileChangeEntry[];
  total_added: number;
  total_deleted: number;
}

export interface ReviewTarget {
  messageId: string;
  turnPrompt: string;
  changes: TurnFileChanges;
  selectedPath?: string;
}
