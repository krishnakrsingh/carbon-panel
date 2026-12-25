import React, { useEffect, useRef } from 'react';
import { EditorState, type Extension } from '@codemirror/state';
import { EditorView, keymap } from '@codemirror/view';
import { basicSetup } from 'codemirror';
import { javascript } from '@codemirror/lang-javascript';
import { json } from '@codemirror/lang-json';
import { yaml } from '@codemirror/lang-yaml';
import { python } from '@codemirror/lang-python';
import { sql } from '@codemirror/lang-sql';
import { oneDark } from '@codemirror/theme-one-dark';

function detectLang(filename = ''): Extension | null {
  const f = filename.toLowerCase();
  if (/\.(m?js|cjs|ts|jsx|tsx)$/.test(f)) return javascript({ typescript: /\.tsx?$/.test(f), jsx: /\.[jt]sx$/.test(f) });
  if (/\.json$/.test(f)) return json();
  if (/\.ya?ml$/.test(f)) return yaml();
  if (/\.py$/.test(f)) return python();
  if (/\.sql$/.test(f)) return sql();
  return null;
}

export function CodeEditor({
  value,
  onChange,
  filename = '',
  onSave,
  height = '440px',
  readOnly = false,
}: {
  value: string;
  onChange?: (val: string) => void;
  filename?: string;
  onSave?: () => void;
  height?: string;
  readOnly?: boolean;
}) {
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const onChangeRef = useRef(onChange);
  const onSaveRef = useRef(onSave);
  onChangeRef.current = onChange;
  onSaveRef.current = onSave;

  useEffect(() => {
    if (!hostRef.current) return;
    const isDark = document.documentElement.classList.contains('dark');
    const lang = detectLang(filename);

    const extensions: Extension[] = [
      basicSetup,
      EditorView.lineWrapping,
      EditorState.readOnly.of(readOnly),
      EditorView.theme({
        '&': { height, fontSize: '12.5px', fontFamily: 'var(--font-mono)' },
        '.cm-scroller': { overflow: 'auto', fontFamily: 'var(--font-mono)' },
        '.cm-content': { padding: '8px 0' },
      }),
      keymap.of([
        {
          key: 'Mod-s',
          run: () => {
            onSaveRef.current?.();
            return true;
          },
        },
      ]),
      EditorView.updateListener.of((update) => {
        if (update.docChanged) {
          onChangeRef.current?.(update.state.doc.toString());
        }
      }),
    ];
    if (lang) extensions.push(lang);
    if (isDark) extensions.push(oneDark);

    const view = new EditorView({
      state: EditorState.create({ doc: value, extensions }),
      parent: hostRef.current,
    });
    viewRef.current = view;

    return () => {
      view.destroy();
      viewRef.current = null;
    };
  }, [filename, readOnly, height]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const current = view.state.doc.toString();
    if (value !== current) {
      view.dispatch({
        changes: { from: 0, to: current.length, insert: value },
      });
    }
  }, [value]);

  return (
    <div
      ref={hostRef}
      className="overflow-hidden rounded-[8px] border border-[#ebebeb] bg-white dark:border-[#262626] dark:bg-[#0f0f0f]"
    />
  );
}
