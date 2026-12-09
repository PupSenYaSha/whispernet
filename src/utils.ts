import type { AppSettings } from './types';
import { isAppLockSet } from './appLock';

export const defaultSettings: AppSettings = {
  theme: 'light',
  accentColor: 'purple',
  language: 'en',
  notifications: true,
  soundEnabled: true,
  notificationPreview: true,
  fontSize: 'normal',
  compactMode: false,
  disappearingTTL: 'off',
  screenshotProtection: false,
  appLockEnabled: false,
  appLockAutoLockMs: 5 * 60_000,
  // The figure the send path actually used, now that it reads this. It used to be declared as 5 s here and
  // hardcoded to 2 s in `markRead`, so a reader changing the setting changed nothing at all.
  readReceiptsDelayMs: 2_000,
  sendTypingIndicators: true,
  sendReadReceipts: true,
};

export function cn(...classes: (string | boolean | undefined | null)[]): string {
  return classes.filter(Boolean).join(' ');
}

export interface MessageControls { edit: boolean; remove: boolean; report: boolean }

/**
 * Who may correct, remove or report a message.
 *
* Authorship decides all three, and nothing else. These controls once hung off the sealed-sender
 * flag, which had the two halves of a private chat exactly backwards: the reader of an anonymous
 * message was handed the pencil and the bin, and the person who had actually written it could do
 * nothing but delete. Nobody can rewrite someone else's words.
 *
 * Reporting is a different question and is not about authorship at all: it is about who was on the
 * receiving end. Everyone can report what was sent to them, which is exactly why a report is refused
 * when the reporter is the author.
 *
 * Media is excluded from editing because there is no text to correct.
 */
export function messageControls(message: { isOwn: boolean }, isMedia = false): MessageControls {
  return {
    edit: message.isOwn && !isMedia,
    remove: message.isOwn,
    report: !message.isOwn,
  };
}

export async function getDeviceLabel(): Promise<string> {

  let high: any;
  try {
    const uad = (navigator as any).userAgentData;
    if (uad && typeof uad.getHighEntropyValues === 'function') {
      high = await Promise.race([
        uad.getHighEntropyValues(['platformVersion', 'model', 'uaFullVersion', 'platform']),
        new Promise((resolve) => setTimeout(() => resolve(undefined), 800)),
      ]);
    }
  } catch { high = undefined; }
  return deviceLabel(navigator.userAgent, high);
}

function deviceLabel(ua: string, high?: any): string {
  const lower = ua.toLowerCase();

  let browser = 'Web';
  if (/edg\//.test(lower)) browser = 'Edge';
  else if (/opr\/|opera/.test(lower)) browser = 'Opera';
  else if (/samsungbrowser\//.test(lower)) browser = 'Samsung Internet';
  else if (/chrome\//.test(lower) && !/chromium/.test(lower)) browser = 'Chrome';
  else if (/chromium/.test(lower)) browser = 'Chromium';
  else if (/firefox\//.test(lower)) browser = 'Firefox';
  else if (/safari\//.test(lower)) browser = 'Safari';
  const browserVer = (lower.match(/edg\/(\d+)|opr\/(\d+)|chrome\/(\d+)|firefox\/(\d+)/) || []);
  if (browserVer[1] || browserVer[2] || browserVer[3] || browserVer[4]) {
    browser += ' ' + (browserVer[1] || browserVer[2] || browserVer[3] || browserVer[4]);
  }

  let os = 'Desktop';
  const platform = (high && high.platform) || (navigator as any).userAgentData?.platform || '';

  if (/android/.test(lower) || platform === 'Android') {
    const ver = (lower.match(/android (\d+(?:\.\d+)?)/) || [])[1] || '';
    const m = ua.match(/Android[\d.]*[;\s]+([^;]+?)(?:\s+Build[^;)]*)?\)/i);
    let model = (m && m[1].trim()) || '';
    if (!model && high && typeof high.model === 'string' && high.model) model = high.model;
    model = model.replace(/_/g, ' ').trim();
    os = ver ? `Android ${ver}` : 'Android';
    if (model && !/build/i.test(model)) os += ` · ${model}`;
  } else if (/iphone|ipad|ipod/.test(lower) || platform === 'iPhone' || platform === 'iPad' || platform === 'iPod') {
    const vm = (lower.match(/os (\d+)(?:_(\d+))?/) || []);
    const ver = vm[1] ? ` ${vm[1]}` + (vm[2] ? `.${vm[2]}` : '') : '';
    let model = 'iPhone';
    if (platform === 'iPad' || /ipad/.test(lower)) model = 'iPad';
    else if (/ipod/.test(lower)) model = 'iPod';
    os = `${model} iOS${ver}`;
  } else if (/windows nt 10/.test(lower) || platform === 'Win32') {
    const pv = high && typeof high.platformVersion === 'string' ? high.platformVersion : '';
    const major = parseInt(pv.split('.')[0], 10);
    if (pv && major >= 15) os = 'Windows 11';
    else if (pv && major >= 13) os = 'Windows 10';
    else os = 'Windows 10/11';
  } else if (/windows nt/.test(lower) || /windows\s*win/.test(lower)) {
    os = 'Windows';
  } else if (/mac os x|macintosh/.test(lower) || platform === 'macOS') {
    const m = lower.match(/mac os x (\d+)[._](\d+)/);
    os = 'macOS' + (m ? ` ${m[1]}.${m[2]}` : '');
  } else if (/linux/.test(lower) || platform === 'Linux') {
    os = 'Linux';
  }

  if (window.__wnDesktop) {
    return os === 'Desktop' ? 'WhisperNet Desktop' : `WhisperNet Desktop · ${os}`;
  }
  return `${browser} · ${os}`;
}

export function formatTime(timestamp: number): string {
  const date = new Date(timestamp);
  const now = new Date();
  if (date.toDateString() === now.toDateString()) {
    return date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  }
  if (date.getFullYear() === now.getFullYear()) {
    return date.toLocaleDateString([], { month: 'short', day: 'numeric' }) +
           ' ' + date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  }
  return date.toLocaleDateString([], { year: 'numeric', month: 'short', day: 'numeric' });
}

export function getAvatarText(nickname: string): string {
  const words = (nickname || '').split(/[_\-\s]+/).filter(Boolean);
  if (words.length >= 2) {
    return (words[0][0] + words[1][0]).toUpperCase();
  }
  return (words[0]?.charAt(0) || '?').toUpperCase();
}

const AVATAR_GRADIENTS = [
  'linear-gradient(135deg, #7c3aed, #a78bfa)',
  'linear-gradient(135deg, #2563eb, #60a5fa)',
  'linear-gradient(135deg, #059669, #34d399)',
  'linear-gradient(135deg, #dc2626, #f87171)',
  'linear-gradient(135deg, #ea580c, #fb923c)',
  'linear-gradient(135deg, #db2777, #f472b6)',
  'linear-gradient(135deg, #0d9488, #2dd4bf)',
  'linear-gradient(135deg, #4f46e5, #818cf8)',
  'linear-gradient(135deg, #d97706, #fbbf24)',
  'linear-gradient(135deg, #0284c7, #38bdf8)',
];

export function getAvatarGradient(nickname: string): string {
  let hash = 5381;
  for (let i = 0; i < nickname.length; i++) {
    hash = ((hash << 5) + hash + nickname.charCodeAt(i)) | 0;
  }
  return AVATAR_GRADIENTS[Math.abs(hash) % AVATAR_GRADIENTS.length];
}

export function avatarUrl(userId: string, ext: string | null | undefined, updatedAt: number | null | undefined): string | null {
  if (!userId || !ext) return null;
  return `${window.location.origin}/api/avatar/${userId}?v=${updatedAt || 0}`;
}

export function formatProfileDate(timestamp: number): string {
  const d = new Date(timestamp);
  return d.toLocaleDateString([], { year: 'numeric', month: 'long', day: 'numeric' });
}

/**
 * A `localStorage.setItem` that cannot throw.
 *
 * Every read of this app's own storage is guarded, because a private-mode browser refuses it and the
 * refusal was thrown out of whatever asked. The writes were not: a full disk raised a QuotaExceededError
 * out of `dispatch` and React tore the tree down, so toggling one setting bricked the app. The settings
 * write has moved out of the reducer altogether; the contact-name map is still written from inside it, so
 * this is what both of them go through.
 */
export function writeLocal(key: string, value: unknown): boolean {
  try {
    localStorage.setItem(key, JSON.stringify(value));
    return true;
  } catch {
    return false;
  }
}

export function loadSettings(): AppSettings {
  let saved: string | null = null;
  try {
    saved = localStorage.getItem('wn_settings');
  } catch { /* private mode, or storage turned off entirely */ }
  if (saved) {
    try {
      const parsed = JSON.parse(saved);
      const settings: AppSettings = { ...defaultSettings, ...parsed };
      // the flag used to live in its own key, so an existing installation keeps its choice
      if (typeof settings.screenshotProtection !== 'boolean') {
        settings.screenshotProtection = !!localStorage.getItem('wn_screenshot_prot');
      }
      // A blob written before this field existed, or one that does not carry a boolean here, must not be
      // read as "the lock is off". `appLock.ts` goes to real trouble to fail closed on a damaged hash, and
      // the settings blob was the hole beside it: a truncated write meant no lock screen at all, and
      // Settings reporting a passcode as off while `wn_app_lock_hash` sat there still holding one. A lock
      // that claims to be off is believed, so the hash decides when the blob cannot.
      if (typeof settings.appLockEnabled !== 'boolean') settings.appLockEnabled = isAppLockSet();
      return settings;
    } catch { /* unreadable: fall through and fail closed instead */ }
  }
  return { ...defaultSettings, appLockEnabled: isAppLockSet() };
}

/**
 * Whether a URL is one the media proxy may be asked to fetch.
 *
 * The attachment address comes out of a message body, so a body somebody else wrote decides it. One path
 * checked it and the decrypted path did not, which meant the two disagreed about what a media URL is and
 * the decrypted one widened what reached the same-origin proxy: `javascript:`, `data:` and `blob:` all
 * reach it as a query string the server then fetches.
 */
export function safeMediaUrl(url: string | null | undefined): string | null {
  if (typeof url !== 'string') return null;
  const trimmed = url.trim();
  return /^https?:\/\//i.test(trimmed) ? trimmed : null;
}

export const translations = {
  en: {
    connecting: 'Connecting...',
    reconnecting: 'Reconnecting...',
    status_connected: 'Connected',
    status_disconnected: 'No connection',
    server_unreachable: 'Server is unreachable. Check your connection.',
    retry: 'Retry',
    status_connecting: 'Connecting...',
    settings: 'Settings',
    general: 'Global Chat',
    theme: 'Theme',
    theme_dark: 'Dark',
    theme_light: 'Light',
    language: 'Language',
    lang_ru: 'Русский',
    enable_notifications: 'Enable notifications',
    message_sound: 'Message sound',
    cancel: 'Cancel',
    back: 'Back',
    done: 'Done',
    login: 'Login',
    register: 'Register',
    nickname: 'Nickname',
    password: 'Password',
    nickname_placeholder: 'Enter nickname (3-16 chars)',
    password_create: 'Create password (8-64 chars, letters + numbers)',
    password_enter: 'Enter password',
    create_account: 'Create Account',
    sign_in: 'Sign In',
    creating_account: 'Creating account...',
    pow_working: 'Checking your device',
    pow_working_short: 'Checking...',
    pow_explainer: 'Creating an account asks your device to do a short calculation. It is what stops one person making a hundred accounts, and why this is not instant.',
    pow_cancel: 'Cancel',
    signing_in: 'Signing in...',
    nickname_hint: 'Nickname: 3-16 chars, letters/numbers/_- only',
    type_message: 'Type a message...',
    not_connected: 'Not connected',
    send_message: 'Send message',
    close_settings: 'Close settings',
    logout: 'Log out',
    confirm_logout: 'Log out of account?',
    confirm_logout_desc: 'You will need to sign in again; this also frees this device\'s session slot.',
    online_users: 'Online',
    no_messages: 'No messages yet. Say hello!',
    delete: 'Delete',
    font_size: 'Font size',
    font_small: 'Small',
    font_normal: 'Normal',
    font_large: 'Large',
    compact_mode: 'Compact mode',
    no_chats: 'No chats yet',
    search_placeholder: 'Search...',
    search_in_chat: 'Search in this chat',
    search_dm_note: 'Search reads the words the server holds. A private message is stored encrypted, so there is nothing there to match — search looks at the global chat only.',
    notification_preview: 'Show message text',
    notification_preview_desc: 'Off means a notification says who wrote and nothing else. Notifications are drawn by the operating system, outside this app.',
    app_lock: 'Passcode lock',
    app_lock_desc: 'Asks for a code before the conversation is shown. About this device, not the account: nothing is re-encrypted and nothing is sent with it.',
    app_lock_new: 'New code, 6 to 12 digits',
    app_lock_repeat: 'Repeat the code',
    app_lock_set: 'Turn on',
    app_lock_remove: 'Turn off',
    app_lock_remove_desc: 'Enter the account password to turn the lock off.',
    app_lock_mismatch: 'The two codes do not match',
    app_lock_wrong_password: 'That is not the account password',
    app_lock_auto: 'Lock after',
    app_lock_never: 'On launch',
    app_lock_1m: '1 min',
    app_lock_5m: '5 min',
    app_lock_15m: '15 min',
    app_lock_title: 'Locked',
    app_lock_enter: 'Code',
    app_lock_wrong: 'Wrong code',
    app_lock_wait: 'Too many attempts. Try again in',
    app_lock_damaged: 'The code saved on this device could not be read, so it cannot be checked. The passcode lock has to be turned off before the app will open.',
    app_lock_damaged_reset: 'Turn the lock off',
    unlock: 'Unlock',
    export_keys: 'Encrypted key backup',
    sec_keys: 'Keys and identity',
    change_password: 'Change password',
    change_password_action: 'Change',
    change_password_desc: 'Re-encrypts this device\'s keys under a new password. Nothing is signed out, and nobody else is affected.',
    current_password: 'Current password',
    new_password: 'New password',
    confirm_new_password: 'Repeat new password',
    password_required: 'Enter the new password.',
    password_too_short: 'Use at least 8 characters.',
    password_mismatch: 'The two passwords do not match.',
    password_changed: 'Password changed.',
    password_change_failed: 'Could not change the password. Check the current one.',
    export_keys_action: 'Export my keys',
    export_keys_desc: 'Writes a file holding your private key encrypted under your account password. Keep it somewhere you control — it is the only thing that can read your old messages on a new device.',
    keys_exported: 'Keys exported',
    keys_export_failed: 'Could not export — the keys are not available',
    reset_encryption: 'Reset encryption identity',
    reset_encryption_desc: 'Throws away this device’s identity key and every conversation built on it. Use it when a reinstall or a wiped browser has left the app unable to read anything.',
    reset_encryption_action: 'Reset identity',
    reset_encryption_confirm: 'Every private message already received on this device becomes unreadable, and every contact sees your key change. This cannot be undone from here — the backup above is what restores anything.',
    scroll_to_bottom: 'Scroll to the newest message',
    more_actions: 'More',
    copy_text: 'Copy text',
    forward: 'Forward',
    forward_to: 'Forward to…',
    pin: 'Pin',
    unpin: 'Unpin',
    pinned: 'Pinned',
    pinned_note: 'Pins are kept on this device only.',
    pin_not_loaded: 'more pin from earlier - open the conversation to load it',
    pins_not_loaded: 'more pins from earlier - open the conversation to load them',
    jump_to_quoted: 'Go to the quoted message',
    encrypted_message: 'Encrypted message',
    new_message: 'New message',
    emoji_more: 'More reactions',
    emoji_frequent: 'Frequent',
    emoji_smileys: 'Faces',
    emoji_gestures: 'Gestures',
    emoji_hearts: 'Hearts',
    emoji_symbols: 'Symbols',
    emoji_objects: 'Objects',
    filters: 'Filters',
    filter_all: 'All',
    filter_unread: 'Unread',
    filter_personal: 'People',
    filter_unread_empty: 'Nothing unread',
    search_messages_hint: 'Type at least two characters',
    search_messages_none: 'No messages found',
    search_results: 'Results',
    no_results: 'Nothing found',
    chats: 'Chats',
    global_chat: 'Global Chat',
    global_chat_desc: 'Public chat',
    groups: 'Groups',
    groups_all: 'All',
    create_group: 'Create Group',
    search_groups: 'Search groups...',
    no_groups: 'No groups yet',
    stickers: 'Stickers',
    no_sticker_packs: 'No sticker packs available',
    members: 'members',
    admin: 'Admin',
    member: 'Member',
    group_settings: 'Group Settings',
    group_info: 'Group Info',
    edit_group: 'Edit Group',
    leave_group: 'Leave Group',
    delete_group: 'Delete Group',
    add_members: 'Add Members',
    remove_member: 'Remove Member',
    make_admin: 'Make Admin',
    invite_code: 'Invite Code',
    copy_invite: 'Copy Invite',
    join_by_invite: 'Join by Invite Code',
    group_name: 'Group Name',
    group_description: 'Description',
    group_private: 'Private Group',
    group_created: 'Group Created',
    group: 'Group',
    channel: 'Channel',
    channel_desc: 'Broadcast channel — only admins can post',
    group_joined: 'Joined Group',
    group_left: 'Left Group',
    group_deleted: 'Group Deleted',
    group_updated: 'Group Updated',
    member_added: 'Member Added',
    member_removed: 'Member Removed',
    group_name_required: 'Group name is required',
    create_group_desc: 'Choose a name and optional description for your group.',
    create_group_failed: 'Could not create the group. Try again.',
    created: 'Created',
    creator: 'Creator',
    save: 'Save',
    leave_group_confirm: 'Are you sure you want to leave this group?',
    delete_group_confirm: 'Are you sure you want to delete this group? This cannot be undone.',
    cannot_remove_self: 'You cannot remove yourself. Use "Leave Group" instead.',
    cannot_remove_admin: 'Only the group creator can remove another admin.',
    remove_member_confirm: 'Remove {name} from this group?',
    group_type: 'Group type',
    add_member_nick: 'Nickname',
    add: 'Add',
    user_not_found: 'User not found',
    cannot_add_self: "You can't add yourself",
    already_member: 'Already a member',
    group_add_failed: 'Could not add member',
    home: 'Home',
    about_desc: 'Minimalist messenger with end-to-end encryption. Private, self-hosted, lightweight and fast. Your data stays on your server.',
    online: 'Online',
    offline: 'Offline',
    typing: 'typing…',
    someone_typing: 'someone is typing…',
    identity_changed: 'one of their devices was replaced',
    forward_media_unsupported: 'An attachment cannot be forwarded — its key belongs to the conversation it was sent to. Open it, save it, and send it again.',
    not_for_this_device: 'Not readable on this device',
    unreachable_devices: 'Not delivered to {count} of their devices',
    unreachable_devices_hint: 'A separate encrypted copy is sealed for each of their devices, and one of them could not be reached — usually a device that has been offline long enough for its keys to have aged out. The message reached the others.',
    identity_changed_hint: 'One of this contact’s devices stopped publishing the key this conversation was built on — what a reinstall of one device looks like, and what a server handing out a key nobody asked for also looks like. Their account identity key is unchanged, so your safety numbers still match; this is about a device, not about who they are.',
    read: 'Read',
    delivered: 'Delivered',
    banned: 'Banned',
    sec_appearance: 'Appearance',
    sec_text: 'Text',
    sec_notifications: 'Notifications',
    import_keys: 'Import Keys',
    screenshot_prot: 'Screenshot Protection',
    send_typing: 'Send typing indicators',
    send_read_receipts: 'Send read receipts',
    sessions: 'Active Sessions',
    privacy_e2ee_title: 'End-to-end encrypted',
    privacy_e2ee_note: 'Nobody but the two of you can read a private message, this server included. It does record who was in the conversation and when, which is what lets a report or a block be acted on.',
    sessions_desc: 'Manage connected devices',
    sessions_note: 'Up to 3 active sessions. Logging in from a new device while at the limit is rejected until you revoke an older session.',
    current_session: 'This device',
    editing_message: 'Editing message',
    edit_failed: 'Could not save the correction. The message was left as it was — your text is still here.',
    safety_number: 'Safety number',
    safety_number_show: 'Show',
    safety_number_hide: 'Hide',
    safety_number_hint: 'Compare this with the same number on their screen, in person or over a call you both recognise. If they match, no server in between has swapped your keys.',
    safety_number_unavailable: 'No key published yet. This person has to send a message first.',
    safety_number_verified: 'Verified',
    confirm_revoke_title: 'Sign out this device?',
    confirm_revoke_desc: 'The device will be signed out and will need to sign in again. Its access to this account ends immediately:',
    safety_number_mark_verified: 'Mark as verified',
    safety_number_unverify: 'Verified — tap to undo',
    safety_number_download_qr: 'Download QR code',
    admin_section: 'Moderation',
    admin_reports: 'Reports',
    admin_no_reports: 'No reports yet',
    admin_ban: 'Ban',
    admin_unban: 'Unban',
    admin_ban_nick: 'Ban by nickname',
    admin_ban_hint: '@nickname',
    admin_confirm_ban: 'Ban this user?',
    admin_confirm_unban: 'Unban this user?',
    admin_blocked: 'Blocked users',
    admin_blocked_empty: 'No one is banned',
    admin_unblock: 'Unblock',
    admin_channel_general: 'General chat',
    admin_channel_dm: 'DM',
    block: 'Block',
    block_dialog_title: 'Block user',
    block_dialog_desc: 'Block this user? They will no longer be able to send you messages.',
    blocked_chat_hint: 'Blocked. Send messages after unblocking',
    unblock: 'Unblock',
    reply: 'Reply',
    edit_message: 'Edit',
    report: 'Report',
    report_title: 'Report user',
    report_desc: 'Tell us what this user did — a moderator will review it.',
    report_reason_scam: 'Scam',
    report_reason_harassment: 'Harassment',
    report_reason_inappropriate: 'Inappropriate content',
    report_reason_other: 'Other',
    report_send: 'Send report',
    report_sent: 'Report sent. Thank you for helping keep WhisperNet safe.',
    report_failed: 'Could not send the report. Please try again.',
    try_again: 'Try again',
    sending: 'Sending...',
    report_hint: 'Briefly describe the issue (optional)',
    report_from_profile: 'Profile',
    you: 'you',
    edited: 'edited',
    reactions: 'Reactions',
    close: 'Close',
    attach_file: 'Attach file',
    video_att: 'Video',
    voice_message: 'Voice message',
    voice_record_failed: 'Failed to record voice message',
    voice_playback_failed: 'Failed to play voice message',
    stop_recording: 'Stop recording',
    send_voice: 'Send voice message',
    photo_att: 'Photo',
    invalid_url: 'Invalid URL',
    qr_scan_title: 'Scan QR code',
    qr_scan_hint: 'Point the camera at the QR code shown on the other person\'s screen.',
    qr_retry: 'Try again',
    qr_match: 'Keys match — contact verified',
    qr_no_match: 'Keys do not match — do not trust this contact',
    qr_scan_failed: 'Failed to scan QR code',
    update_available: 'Update Available',
    update_available_desc: 'Version {version} is ready to install.',
    update_version: 'Version ',
    update_downloading: 'Downloading Update',
    update_extracting: 'Installing Update',
    update_wait: 'Please wait...',
    update_ready: 'Update Ready',
    update_ready_desc: 'Version {version} is installed. Restart now to use it.',
    update_failed: 'Update Failed',
    update_error_default: 'An error occurred while updating.',
    update_dismiss: 'Later',
    update_apply: 'Restart now',
    update_declined: 'Update installed. It will be used the next time you start the app.',
    update_decline: 'Not now',
    update_error_no_shell: 'Could not reach the desktop app to confirm. Close and reopen it to pick the update up.',
    ok: 'OK',
    revoke: 'Revoke',
    key_import_err: 'Invalid backup file or wrong password',
    key_import_wrong_account: 'That backup belongs to a different account. Importing it would replace the keys for the one you are signed in to.',
    loading: 'Loading...',
    copied: 'Copied',
    copy_failed: 'Could not copy',
    key_setup_title: 'No Encryption Keys Found',
    key_setup_desc: 'This device has no encryption keys. Import a backup to access your existing messages, or generate new keys (old messages will be unreadable).',
    key_setup_new: 'Generate New Keys',
    key_setup_new_confirm: 'Warning: old encrypted messages will be unreadable. Continue?',
    enter_backup_password: 'Enter backup password:',
    accent_color: 'Accent color',
    accent_purple: 'Purple',
    accent_blue: 'Blue',
    accent_green: 'Green',
    accent_red: 'Red',
    accent_orange: 'Orange',
    accent_pink: 'Pink',
    accent_teal: 'Teal',
    accent_indigo: 'Indigo',
    sec_privacy: 'Privacy',
    disappearing_messages: 'Disappearing Messages',
    disappearing_off: 'Off',
    disappearing_24h: '24 Hours',
    disappearing_7d: '7 Days',
    disappearing_30d: '30 Days',
    media_decrypt_error: 'Could not decrypt attachment',
    today: 'Today',
    yesterday: 'Yesterday',
    profile: 'Profile',
    edit_avatar: 'Change photo',
    remove_avatar: 'Remove photo',
    avatar_upload_failed: 'Could not process image',
    load_earlier: 'Load earlier messages',
    message_too_long: 'Message is longer than 2000 characters',
    upload_failed: 'Could not upload the file',
    upload_unsupported: 'Only images and videos can be sent',
    upload_too_large: 'The file is larger than 1000 MB',
    upload_offline: 'No connection, try again when online',
    upload_keys_missing: 'Encryption keys are not ready yet, try again in a moment',
    upload_encrypt_failed: 'Could not encrypt, the session was reset, send again',
    avatar_saving: 'Saving…',
    change_photo_confirm: 'Change profile photo?',
    message_user: 'Message',
    call_user: 'Call',
    blocked_profile: 'Blocked',
    unblock_profile: 'Unblock',
    my_profile: 'My Profile',
    my_profile_online: 'Online',
    my_profile_offline: 'Offline',
    registered: 'Registered',
  },  ru: {
    connecting: 'Подключение...',
    reconnecting: 'Переподключение...',
    status_connected: 'Подключено',
    status_disconnected: 'Нет соединения',
    server_unreachable: 'Сервер недоступен. Проверьте соединение.',
    retry: 'Повторить',
    status_connecting: 'Подключение...',
    settings: 'Настройки',
    general: 'Общий чат',
    theme: 'Тема',
    theme_dark: 'Тёмная',
    theme_light: 'Светлая',
    language: 'Язык',
    lang_ru: 'Русский',
    enable_notifications: 'Включить уведомления',
    message_sound: 'Звук сообщений',
    cancel: 'Отмена',
    back: 'Назад',
    done: 'Готово',
    login: 'Войти',
    register: 'Регистрация',
    nickname: 'Никнейм',
    password: 'Пароль',
    nickname_placeholder: 'Введите никнейм (3–16 символов)',
    password_create: 'Создайте пароль (8–64 символа, буквы и цифры)',
    password_enter: 'Введите пароль',
    create_account: 'Создать аккаунт',
    sign_in: 'Войти',
    creating_account: 'Создание аккаунта...',
    pow_working: 'Проверяем устройство',
    pow_working_short: 'Проверка...',
    pow_explainer: 'Для регистрации устройство выполняет небольшое вычисление. Именно оно не даёт одному человеку завести сто аккаунтов — поэтому регистрация не мгновенная.',
    pow_cancel: 'Отмена',
    signing_in: 'Вход...',
    nickname_hint: 'Никнейм: 3–16 символов, только буквы, цифры, _ и -',
    type_message: 'Напишите сообщение...',
    not_connected: 'Нет соединения',
    send_message: 'Отправить сообщение',
    close_settings: 'Закрыть настройки',
    logout: 'Выйти',
    confirm_logout: 'Выйти из аккаунта?',
    confirm_logout_desc: 'Вам придётся войти снова; это также освободит слот сессии на этом устройстве.',
    online_users: 'В сети',
    no_messages: 'Пока нет сообщений. Поздоровайтесь!',
    delete: 'Удалить',
    font_size: 'Размер шрифта',
    font_small: 'Мелкий',
    font_normal: 'Обычный',
    font_large: 'Крупный',
    compact_mode: 'Компактный режим',
    no_chats: 'Пока нет чатов',
    search_placeholder: 'Поиск...',
    search_in_chat: 'Поиск в этом чате',
    search_dm_note: 'Поиск идёт по словам, которые есть на сервере. Личное сообщение хранится зашифрованным, и искать по нему нечего — поиск работает только по общему чату.',
    notification_preview: 'Показывать текст сообщения',
    notification_preview_desc: 'Выключено — в уведомлении только имя отправителя, без текста. Уведомления рисует операционная система, за пределами этого приложения.',
    app_lock: 'Блокировка кодом',
    app_lock_desc: 'Спрашивает код, прежде чем показать переписку. Это про устройство, а не про аккаунт: ничего не перешифровывается и ничего не отправляется с этим кодом.',
    app_lock_new: 'Новый код, 6–12 цифр',
    app_lock_repeat: 'Повторите код',
    app_lock_set: 'Включить',
    app_lock_remove: 'Выключить',
    app_lock_remove_desc: 'Введите пароль аккаунта, чтобы выключить блокировку.',
    app_lock_mismatch: 'Коды не совпадают',
    app_lock_wrong_password: 'Это не пароль аккаунта',
    app_lock_auto: 'Блокировать через',
    app_lock_never: 'При запуске',
    app_lock_1m: '1 мин',
    app_lock_5m: '5 мин',
    app_lock_15m: '15 мин',
    app_lock_title: 'Заблокировано',
    app_lock_enter: 'Код',
    app_lock_wrong: 'Неверный код',
    app_lock_wait: 'Слишком много попыток. Повторите через',
    app_lock_damaged: 'Код на этом устройстве не читается, поэтому проверить его нельзя. Блокировку кодом нужно выключить, чтобы открыть приложение.',
    app_lock_damaged_reset: 'Выключить блокировку',
    unlock: 'Разблокировать',
    export_keys: 'Резервная копия ключей',
    sec_keys: 'Ключи и идентичность',
    change_password: 'Смена пароля',
    change_password_action: 'Сменить',
    change_password_desc: 'Перешифрует ключи этого устройства новым паролем. Из сеанса вы не выйдете, на других устройствах ничего не изменится.',
    current_password: 'Текущий пароль',
    new_password: 'Новый пароль',
    confirm_new_password: 'Повторите новый пароль',
    password_required: 'Введите новый пароль.',
    password_too_short: 'Минимум 8 символов.',
    password_mismatch: 'Пароли не совпадают.',
    password_changed: 'Пароль изменён.',
    password_change_failed: 'Не удалось сменить пароль. Проверьте текущий.',
    export_keys_action: 'Выгрузить мои ключи',
    export_keys_desc: 'Создаёт файл с приватным ключом, зашифрованным паролем аккаунта. Храните его у себя — только он прочитает старые сообщения на новом устройстве.',
    keys_exported: 'Ключи выгружены',
    keys_export_failed: 'Не удалось выгрузить — ключи недоступны',
    reset_encryption: 'Сбросить ключ шифрования',
    reset_encryption_desc: 'Удаляет ключ идентичности этого устройства и все разговоры, построенные на нём. Пригодится, если после переустановки или очистки браузера ничего не читается.',
    reset_encryption_action: 'Сбросить ключ',
    reset_encryption_confirm: 'Все личные сообщения, уже полученные на этом устройстве, станут нечитаемыми, а у собеседников изменится ваш ключ. Отменить это отсюда нельзя — восстанавливает только резервная копия выше.',
    scroll_to_bottom: 'К последнему сообщению',
    more_actions: 'Ещё',
    copy_text: 'Копировать текст',
    forward: 'Переслать',
    forward_to: 'Переслать в…',
    pin: 'Закрепить',
    unpin: 'Открепить',
    pinned: 'Закреплено',
    pinned_note: 'Закрепления хранятся только на этом устройстве.',
    pin_not_loaded: 'и ещё закреплено ранее — откройте диалог, чтобы загрузить',
    pins_not_loaded: 'и ещё закреплено ранее — откройте диалог, чтобы загрузить',
    jump_to_quoted: 'Перейти к цитируемому сообщению',
    encrypted_message: 'Зашифрованное сообщение',
    new_message: 'Новое сообщение',
    emoji_more: 'Больше реакций',
    emoji_frequent: 'Частые',
    emoji_smileys: 'Лица',
    emoji_gestures: 'Жесты',
    emoji_hearts: 'Сердца',
    emoji_symbols: 'Символы',
    emoji_objects: 'Предметы',
    filters: 'Фильтры',
    filter_all: 'Все',
    filter_unread: 'Непрочитанные',
    filter_personal: 'Люди',
    filter_unread_empty: 'Непрочитанных нет',
    search_messages_hint: 'Введите минимум два символа',
    search_messages_none: 'Сообщения не найдены',
    search_results: 'Результаты',
    no_results: 'Ничего не найдено',
    chats: 'Чаты',
    global_chat: 'Общий чат',
    global_chat_desc: 'Общий чат',
    groups: 'Группы',
    groups_all: 'Все',
    create_group: 'Создать группу',
    search_groups: 'Поиск групп...',
    no_groups: 'Ещё нет групп',
    stickers: 'Стикеры',
    no_sticker_packs: 'Нет доступных пакетов стикеров',
    members: 'участников',
    admin: 'Админ',
    member: 'Участник',
    group_settings: 'Настройки группы',
    group_info: 'Информация о группе',
    edit_group: 'Редактировать группу',
    leave_group: 'Покинуть группу',
    delete_group: 'Удалить группу',
    add_members: 'Добавить участников',
    remove_member: 'Удалить участника',
    make_admin: 'Сделать админом',
    invite_code: 'Код приглашения',
    copy_invite: 'Копировать приглашение',
    join_by_invite: 'Присоединиться по коду',
    group_name: 'Название группы',
    group_description: 'Описание',
    group_private: 'Приватная группа',
    group_created: 'Группа создана',
    group: 'Группа',
    channel: 'Канал',
    channel_desc: 'Канал для вещания — только админы могут публиковать',
    group_joined: 'Вы присоединились к группе',
    group_left: 'Вы покинули группу',
    group_deleted: 'Группа удалена',
    group_updated: 'Группа обновлена',
    member_added: 'Участник добавлен',
    member_removed: 'Участник удалён',
    group_name_required: 'Название группы обязательно',
    create_group_desc: 'Придумайте название и добавьте описание группы.',
    create_group_failed: 'Не удалось создать группу. Попробуйте ещё раз.',
    created: 'Создано',
    creator: 'Создатель',
    save: 'Сохранить',
    leave_group_confirm: 'Вы уверены, что хотите покинуть эту группу?',
    delete_group_confirm: 'Вы уверены, что хотите удалить эту группу? Это нельзя отменить.',
    cannot_remove_self: 'Вы не можете удалить себя. Используйте "Покинуть группу".',
    cannot_remove_admin: 'Только создатель группы может удалить другого админа.',
    remove_member_confirm: 'Удалить {name} из группы?',
    group_type: 'Тип группы',
    add_member_nick: 'Ник пользователя',
    add: 'Добавить',
    user_not_found: 'Пользователь не найден',
    cannot_add_self: 'Нельзя добавить себя',
    already_member: 'Уже является участником',
    group_add_failed: 'Не удалось добавить участника',
    home: 'Главная',
    about_desc: 'Минималистичный мессенджер со сквозным шифрованием. Приватный, самостоятельно размещаемый, лёгкий и быстрый. Ваши данные остаются на вашем сервере.',
    online: 'В сети',
    offline: 'Не в сети',
    typing: 'печатает…',
    someone_typing: 'кто-то печатает…',
    identity_changed: 'одно из устройств собеседника заменено',
    forward_media_unsupported: 'Вложение нельзя переслать — его ключ относится к разговору, в котором оно отправлено. Откройте его, сохраните и отправьте заново.',
    not_for_this_device: 'Не читается на этом устройстве',
    unreachable_devices: 'Не доставлено на {count} их устройств',
    unreachable_devices_hint: 'Для каждого устройства собеседника создаётся отдельная зашифрованная копия, и одно из устройств недоступно — обычно это устройство, которое долго было выключено и у которого устарели ключи. Остальные получили сообщение.',
    identity_changed_hint: 'Одно из устройств собеседника перестало публиковать ключ, на котором построен этот разговор — так выглядит переустановка устройства, и так же выглядит подмена ключей сервером. Ключ аккаунта не изменился, поэтому номера безопасности по-прежнему совпадают: речь об устройстве, а не о человеке.',
    read: 'Прочитано',
    delivered: 'Доставлено',
    banned: 'Заблокирован',
    sec_appearance: 'Оформление',
    sec_text: 'Текст',
    sec_notifications: 'Уведомления',
    import_keys: 'Импорт ключей',
    screenshot_prot: 'Защита от скриншотов',
    send_typing: 'Отправлять индикатор набора',
    send_read_receipts: 'Отправлять квитанции прочтения',
    sessions: 'Активные сессии',
    privacy_e2ee_title: 'Сквозное шифрование',
    privacy_e2ee_note: 'Личное сообщение прочитаете только вы двое, этот сервер включительно. Он записывает, кто был в разговоре и когда, — именно это позволяет разобраться с жалобой или блокировкой.',
    sessions_desc: 'Управление подключёнными устройствами',
    sessions_note: 'До 3 активных сессий. Вход с нового устройства при достижении лимита отклоняется, пока не отозвать одну из старых сессий.',
    current_session: 'Это устройство',
    editing_message: 'Редактирование сообщения',
    edit_failed: 'Не удалось сохранить исправление. Сообщение осталось прежним — текст всё ещё в поле.',
    safety_number: 'Номер безопасности',
    safety_number_show: 'Показать',
    safety_number_hide: 'Скрыть',
    safety_number_hint: 'Сравните его с таким же номером у него на экране — лично или в звонке, который вы оба узнаёте. Если совпало, сервер не подменил ваши ключи.',
    safety_number_unavailable: 'Ключ ещё не опубликован. Собеседник должен сначала отправить сообщение.',
    safety_number_verified: 'Проверен',
    confirm_revoke_title: 'Завершить сеанс этого устройства?',
    confirm_revoke_desc: 'Устройство будет выведено из аккаунта и потребует повторного входа. Его доступ к аккаунту прекращается немедленно:',
    safety_number_mark_verified: 'Отметить как проверенного',
    safety_number_unverify: 'Проверен — нажмите, чтобы отменить',
    safety_number_download_qr: 'Скачать QR-код',
    admin_section: 'Модерация',
    admin_reports: 'Жалобы',
    admin_no_reports: 'Жалоб пока нет',
    admin_ban: 'Заблокировать',
    admin_unban: 'Разблокировать',
    admin_ban_nick: 'Блокировка по никнейму',
    admin_ban_hint: '@никнейм',
    admin_confirm_ban: 'Заблокировать этого пользователя?',
    admin_confirm_unban: 'Разблокировать этого пользователя?',
    admin_blocked: 'Заблокированные пользователи',
    admin_blocked_empty: 'Никто не заблокирован',
    admin_unblock: 'Разблокировать',
    admin_channel_general: 'Общий чат',
    admin_channel_dm: 'Личный чат',
    block: 'Блокировать',
    block_dialog_title: 'Блокировка пользователя',
    block_dialog_desc: 'Заблокировать этого пользователя? Он больше не сможет отправлять вам сообщения.',
    blocked_chat_hint: 'Пользователь заблокирован. Разблокируйте, чтобы отправлять сообщения',
    unblock: 'Разблокировать',
    reply: 'Ответить',
    edit_message: 'Редактировать',
    report: 'Пожаловаться',
    report_title: 'Пожаловаться на пользователя',
    report_desc: 'Расскажите, что сделал этот пользователь, — модератор рассмотрит жалобу.',
    report_reason_scam: 'Мошенничество',
    report_reason_harassment: 'Травля',
    report_reason_inappropriate: 'Неприемлемое содержимое',
    report_reason_other: 'Другое',
    report_send: 'Отправить жалобу',
    report_sent: 'Жалоба отправлена. Спасибо, что помогаете сделать WhisperNet безопаснее.',
    report_failed: 'Не удалось отправить жалобу. Попробуйте ещё раз.',
    try_again: 'Попробовать снова',
    sending: 'Отправка...',
    report_hint: 'Кратко опишите проблему (необязательно)',
    report_from_profile: 'Профиль',
    you: 'вы',
    edited: 'изменено',
    reactions: 'Реакции',
    close: 'Закрыть',
    attach_file: 'Прикрепить файл',
    video_att: 'Видео',
    voice_message: 'Голосовое',
    voice_record_failed: 'Не удалось записать голосовое',
    voice_playback_failed: 'Не удалось воспроизвести голосовое',
    stop_recording: 'Остановить запись',
    send_voice: 'Отправить голосовое',
    photo_att: 'Фото',
    invalid_url: 'Некорректная ссылка',
    qr_scan_title: 'Сканировать QR-код',
    qr_scan_hint: 'Наведите камеру на QR-код на экране собеседника.',
    qr_retry: 'Попробовать снова',
    qr_match: 'Ключи совпадают — контакт проверен',
    qr_no_match: 'Ключи не совпадают — не доверяйте этому контакту',
    qr_scan_failed: 'Не удалось отсканировать QR-код',
    update_available: 'Доступно обновление',
    update_available_desc: 'Версия {version} готова к установке.',
    update_version: 'Версия ',
    update_downloading: 'Загрузка обновления',
    update_extracting: 'Установка обновления',
    update_wait: 'Пожалуйста, подождите...',
    update_ready: 'Обновление готово',
    update_ready_desc: 'Версия {version} установлена. Перезапустите сейчас, чтобы применить.',
    update_failed: 'Не удалось обновить',
    update_error_default: 'При обновлении произошла ошибка.',
    update_dismiss: 'Позже',
    update_apply: 'Перезапустить сейчас',
    update_declined: 'Обновление установлено. Оно применится при следующем запуске.',
    update_decline: 'Не сейчас',
    update_error_no_shell: 'Не удалось связаться с настольным приложением. Перезапустите его, чтобы обновление применилось.',
    ok: 'ОК',
    revoke: 'Отозвать',
    key_import_err: 'Неверный файл резервной копии или неправильный пароль',
    key_import_wrong_account: 'Эта резервная копия принадлежит другому аккаунту. Её импорт заменит ключи того, с которым вы вошли.',
    loading: 'Загрузка...',
    copied: 'Скопировано',
    copy_failed: 'Не удалось скопировать',
    key_setup_title: 'Ключи шифрования не найдены',
    key_setup_desc: 'На этом устройстве нет ключей шифрования. Импортируйте резервную копию, чтобы открыть свои сообщения, или создайте новые ключи (старые сообщения станут нечитаемыми).',
    key_setup_new: 'Создать новые ключи',
    key_setup_new_confirm: 'Внимание: старые зашифрованные сообщения станут нечитаемыми. Продолжить?',
    enter_backup_password: 'Введите пароль резервной копии:',
    accent_color: 'Акцентный цвет',
    accent_purple: 'Фиолетовый',
    accent_blue: 'Синий',
    accent_green: 'Зелёный',
    accent_red: 'Красный',
    accent_orange: 'Оранжевый',
    accent_pink: 'Розовый',
    accent_teal: 'Бирюзовый',
    accent_indigo: 'Индиго',
    sec_privacy: 'Приватность',
    disappearing_messages: 'Исчезающие сообщения',
    disappearing_off: 'Выкл.',
    disappearing_24h: '24 часа',
    disappearing_7d: '7 дней',
    disappearing_30d: '30 дней',
    media_decrypt_error: 'Не удалось расшифровать вложение',
    today: 'Сегодня',
    yesterday: 'Вчера',
    profile: 'Профиль',
    edit_avatar: 'Сменить фото',
    remove_avatar: 'Удалить фото',
    avatar_upload_failed: 'Не удалось обработать изображение',
    load_earlier: 'Загрузить более ранние сообщения',
    message_too_long: 'Сообщение длиннее 2000 символов',
    upload_failed: 'Не удалось загрузить файл',
    upload_unsupported: 'Можно отправлять только изображения и видео',
    upload_too_large: 'Файл больше 1000 МБ',
    upload_offline: 'Нет соединения, попробуйте в сети',
    upload_keys_missing: 'Ключи шифрования ещё не готовы, попробуйте через мгновение',
    upload_encrypt_failed: 'Не удалось зашифровать, сессия сброшена, отправьте снова',
    avatar_saving: 'Сохранение…',
    change_photo_confirm: 'Сменить фото профиля?',
    message_user: 'Написать',
    call_user: 'Звонок',
    blocked_profile: 'Заблокирован',
    unblock_profile: 'Разблокировать',
    my_profile: 'Мой профиль',
    my_profile_online: 'В сети',
    my_profile_offline: 'Не в сети',
    registered: 'Зарегистрирован',
  },
} as const;

