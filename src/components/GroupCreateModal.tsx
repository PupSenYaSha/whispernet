import { useState, useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';
import { useConnection } from '../context';
import { useEscapeKey } from '../useEscapeKey';

export interface GroupCreateModalProps {
  open: boolean;
  onClose: () => void;
  onCreated?: (groupId: string) => void;
}

export function GroupCreateModal({ open, onClose, onCreated }: GroupCreateModalProps) {
  const { createGroup, t } = useConnection();
  const [name, setName] = useState('');
  const [description, setDescription] = useState('');
  const [groupType, setGroupType] = useState<'private' | 'channel'>('private');
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const inputRef = useRef<HTMLInputElement>(null);

  useEscapeKey(onClose, open, 75);

  useEffect(() => {
    if (open) {
      inputRef.current?.focus();
      setError(null);
      setName('');
      setDescription('');
      setGroupType('private');
    }
  }, [open]);

  const submit = async () => {
    if (!name.trim()) {
      setError(t('group_name_required'));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      createGroup(name.trim(), description.trim() || undefined, groupType === 'private', groupType === 'channel');
      setBusy(false);
      onClose();
      onCreated?.(name.trim()); // groupId comes from server async
    } catch {
      setBusy(false);
      setError(t('group_create_failed'));
    }
  };

  if (!open) return null;

  return createPortal(
    <div className="fixed inset-0 z-[75] flex items-center justify-center p-4" onClick={onClose}>
      <div className="absolute inset-0 bg-black/60" />
      <div
        className="relative bg-bg-secondary border border-border-default rounded-2xl shadow-2xl max-w-sm w-full p-6"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="w-14 h-14 rounded-2xl bg-accent-primary/15 flex items-center justify-center mx-auto mb-5">
          <svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="rgb(var(--color-accent-primary))" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
            <line x1="12" y1="5" x2="12" y2="19" /><line x1="5" y1="12" x2="19" y2="12" />
          </svg>
        </div>
        <h3 className="text-center text-[17px] font-semibold text-fg-primary mb-1">{t('create_group')}</h3>
        <p className="text-center text-[12px] text-fg-muted leading-relaxed mb-4">{t('create_group_desc')}</p>

        <input
          ref={inputRef}
          type="text"
          autoComplete="off"
          value={name}
          onChange={(e) => setName(e.target.value.slice(0, 64))}
          placeholder={t('group_name')}
          aria-label={t('group_name')}
          className="w-full px-4 py-3 rounded-xl bg-bg-tertiary border border-border-default text-[15px] text-fg-primary placeholder:text-fg-muted focus:outline-none focus:ring-2 focus:ring-accent-primary mb-2"
        />
        <textarea
          value={description}
          onChange={(e) => setDescription(e.target.value.slice(0, 200))}
          placeholder={t('group_description')}
          aria-label={t('group_description')}
          rows={2}
          className="w-full px-4 py-2.5 rounded-xl bg-bg-tertiary border border-border-default text-[15px] text-fg-primary placeholder:text-fg-muted focus:outline-none focus:ring-2 focus:ring-accent-primary mb-3 resize-none"
        />
        <div className="p-3 rounded-xl bg-bg-tertiary border border-border-default mb-3">
          <div className="text-[11px] font-semibold text-fg-muted uppercase tracking-wider mb-2">{t('group_type')}</div>
          <div className="space-y-1">
            <label className="flex items-center gap-2 px-3 py-2 rounded-lg cursor-pointer transition-colors hover:bg-accent-primary/10">
              <input type="radio" name="group-type" value="private" checked={groupType === 'private'} onChange={() => setGroupType('private')} className="accent-accent-primary" />
              <span className="text-[13px] text-fg-primary">{t('group_private')}</span>
            </label>
            <label className="flex items-center gap-2 px-3 py-2 rounded-lg cursor-pointer transition-colors hover:bg-accent-primary/10">
              <input type="radio" name="group-type" value="channel" checked={groupType === 'channel'} onChange={() => setGroupType('channel')} className="accent-accent-primary" />
              <span className="text-[13px] text-fg-primary">{t('channel')}</span>
            </label>
          </div>
        </div>

        {error && <p className="text-[12px] text-status-error mb-3 text-center leading-relaxed">{error}</p>}

        <div className="flex gap-2">
          <button
            onClick={onClose}
            disabled={busy}
            className="flex-1 py-3 rounded-2xl border border-border-default text-fg-primary text-[15px] font-medium hover:bg-bg-tertiary transition-colors disabled:opacity-40"
          >
            {t('cancel')}
          </button>
          <button
            data-testid="group-create-submit"
            onClick={submit}
            disabled={busy || !name.trim()}
            className="flex-1 py-3 rounded-2xl bg-accent-primary text-accent-text text-[15px] font-semibold hover:bg-accent-primary/90 transition-all disabled:opacity-40 shadow-[0_0_15px_rgba(var(--color-accent-rgb),0.4)]"
          >
            {busy ? t('loading') : t('create_group')}
          </button>
        </div>
      </div>
    </div>,
    document.body
  );
}
