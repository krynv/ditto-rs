// The shortcuts of the quick-paste window (Ditto: ActionEnums.cpp, Accels.cpp and the "Quick
// Paste Keyboard" options page): the commands that can be given keys, how a shortcut is written,
// read and shown, which command a key press means, and what stands in a shortcut's way. Nothing
// here touches a page: popup.js carries the commands out, shortcuts-options.js lets the user
// choose the keys.
//
// A shortcut is kept as text, the same on every system:
//
//   "Mod+E"  "F2"  "Shift+Enter"  "Mod+Shift+1"  "Mod+Num1"  "Mod+,"
//   "Mod+K Mod+C"   two keys, pressed one after the other (Ditto: "Enable Second Keypress")
//   "DoubleClick"  "Shift+MiddleClick"   a click (Ditto: "Mouse Click"), alone or one of the two
//
// Mod is Ctrl, or ⌘ on a Mac. Ctrl is the Control key of a Mac and the same as Mod elsewhere;
// Super is the Windows key and the same as Mod on a Mac. A letter is the letter the keyboard
// types (event.key), a digit the key where the digit is (event.code).
'use strict';

(function () {
  const D = window.Ditto;
  const { isMac, t } = D;
  const { mark } = D.i18n;

  /** How many shortcuts a command can have. Ditto has room for ten. */
  const MAX_KEYS = 2;
  /** And how many that begin with a click. As in ditto-core's hotkey_extras.rs. */
  const MAX_CLICKS = 2;
  /** How long a second key is waited for (Ditto: DoubleKeyStrokeTimeout). As in ditto-core's quick_paste_keyboard.rs. */
  const TIMEOUT_MS = { default: 350, min: 50, max: 10000 };
  /** No shortcut is longer than this. As in ditto-core's quick_paste_keyboard.rs. */
  const MAX_LENGTH = 64;

  // ---- the commands -----------------------------------------------------------------------

  // The keys and the clicks (`mouse`) are the defaults. `repeat`: goes on while the key is held
  // down (Ditto: m_handleRepeatKeys). `shiftToo`: its function keys work with Shift as well (Ditto:
  // LoadShortcuts). `transform`: a Special Paste of ditto-core's transform.rs.
  //
  // First what Ditto has in its menus only, or not at all, then Ditto's commands in its order and
  // under its names. popup.js has what each of them does.
  const COMMANDS = [
    { id: 'options', name: mark('Options…'), keys: ['Mod+,'] },
    { id: 'go_to_search', name: mark('Go To Search'), keys: ['Mod+F'] },
    { id: 'select_all', name: mark('Select All'), keys: ['Mod+A'] },
    { id: 'copy_selection_plain_text', name: mark('Copy Selection Plain Text'), keys: ['Mod+Shift+C'] },
    // Ditto saves text and pictures with two commands, "Export To Text File" and "... Image File".
    { id: 'save_to_file', name: mark('Save To File…') },
    { id: 'export_clips', name: mark('Export Clip(s)') },
    { id: 'all_clips', name: mark('All clips') },
    { id: 'remove_from_group', name: mark('Remove from group') },
    { id: 'rename_group', name: mark('Rename Group…') },
    { id: 'delete_group', name: mark('Delete Group…') },
    { id: 'never_auto_delete', name: mark('Never Auto Delete') },
    { id: 'auto_delete', name: mark('Auto Delete') },
    { id: 'remove_hot_key', name: mark('Remove Hot Key') },
    { id: 'remove_quick_paste', name: mark('Remove Quick Paste') },
    { id: 'search_description', name: mark('Search Description') },
    { id: 'search_full_text', name: mark('Search Full Text') },
    { id: 'search_quick_paste', name: mark('Search Quick Paste') },
    { id: 'contains_text_search', name: mark('Contains Text Search') },
    { id: 'regular_expression_search', name: mark('Regular Expression Search') },
    { id: 'wildcard_search', name: mark('Wildcard Search') },
    { id: 'show_thumbnails', name: mark('Show Thumbnails') },
    { id: 'import_ditto_database', name: mark('Import Ditto Database…') },
    { id: 'exit', name: mark('Exit') },

    { id: 'view_full_description', name: mark('View Full Description'), keys: ['F3'], shiftToo: true },
    { id: 'next_full_description', name: mark('Next Full Description'), repeat: true },
    { id: 'previous_full_description', name: mark('Previous Full Description'), repeat: true },
    { id: 'show_context_menu', name: mark('Show Context Menu'), keys: ['Shift+F10'], mouse: ['RightClick'] },
    { id: 'new_group', name: mark('New Group'), keys: ['Mod+F7'] },
    { id: 'new_group_selection', name: mark('New Group Selection'), keys: ['F7'] },
    { id: 'close_window', name: mark('Close Window') },
    { id: 'view_groups', name: mark('View Groups'), keys: ['Mod+G'] },
    { id: 'new_clip', name: mark('New Clip'), keys: ['Mod+N'] },
    { id: 'edit_clip', name: mark('Edit Clip'), keys: ['Mod+E', 'F2'] },
    { id: 'cancel_filter', name: mark('Cancel Filter') },
    { id: 'back_group', name: mark('Back Group') },
    { id: 'toggle_show_persistent', name: mark('Toggle Show Persistent'), keys: ['Ctrl+Space'] },
    { id: 'paste_selected', name: mark('Paste Selected'), mouse: ['DoubleClick'] },
    { id: 'delete_selected', name: mark('Delete Selected'), keys: ['Mod+Backspace', 'Shift+Delete'], repeat: true },
    { id: 'clip_properties', name: mark('Clip Properties'), keys: ['Alt+Enter'] },
    { id: 'paste_selected_plain_text', name: mark('Paste Selected Plain Text'), keys: ['Shift+Enter'] },
    { id: 'move_clip_to_group', name: mark('Move Clip To Group') },
    // There is no taskbar on a Mac.
    ...(isMac ? [] : [{ id: 'show_in_taskbar', name: mark('Option - Show In TaskBar') }]),
    { id: 'compare_selected_clips', name: mark('Compare Selected Clips'), keys: ['Mod+F2'] },
    { id: 'select_left_side_compare', name: mark('Select Left File For Compare') },
    { id: 'select_right_side_and_compare', name: mark('Select Right File And Do Compare') },
    { id: 'export_to_qr_code', name: mark('Export To QR Code') },
    { id: 'save_current_clipboard', name: mark('Save Current Clipboard') },
    { id: 'move_clip_up', name: mark('Move Clip Up'), repeat: true },
    { id: 'move_clip_down', name: mark('Move Clip Down'), repeat: true },
    { id: 'move_clip_top', name: mark('Move Clip Top') },
    { id: 'filter_on_selected_clip', name: mark('Filter On Selected Clip') },
    { id: 'paste_upper_case', name: mark('Paste Upper Case'), transform: 'upper_case' },
    { id: 'paste_lower_case', name: mark('Paste Lower Case'), transform: 'lower_case' },
    { id: 'paste_capitalize', name: mark('Paste Capitalise'), transform: 'capitalize' },
    { id: 'paste_sentence_case', name: mark('Paste Sentence Case'), transform: 'sentence_case' },
    { id: 'paste_remove_line_feeds', name: mark('Paste Remove Line Feeds'), transform: 'remove_line_feeds' },
    { id: 'paste_add_one_line_feed', name: mark('Paste Add One Line Feed'), transform: 'add_one_line_feed' },
    { id: 'paste_add_two_line_feeds', name: mark('Paste Add Two Line Feeds'), transform: 'add_two_line_feeds' },
    { id: 'paste_typoglycemia', name: mark('Paste Typoglycaemia'), transform: 'typoglycemia' },
    // Ditto's own labels with the numbers in them, so that its translations of them apply.
    ...[
      mark('Send to friend 1'), mark('Send to friend 2'), mark('Send to friend 3'), mark('Send to friend 4'), mark('Send to friend 5'),
      mark('Send to friend 6'), mark('Send to friend 7'), mark('Send to friend 8'), mark('Send to friend 9'), mark('Send to friend 10'),
      mark('Send to friend 11'), mark('Send to friend 12'), mark('Send to friend 13'), mark('Send to friend 14'), mark('Send to friend 15'),
    ].map((name, i) => ({ id: `send_to_friend_${i + 1}`, name, friend: i })),
    ...[
      mark('Paste Position 1'), mark('Paste Position 2'), mark('Paste Position 3'), mark('Paste Position 4'), mark('Paste Position 5'),
      mark('Paste Position 6'), mark('Paste Position 7'), mark('Paste Position 8'), mark('Paste Position 9'), mark('Paste Position 10'),
    ].map((name, i) => ({ id: `paste_position_${i + 1}`, name, position: i, keys: [`Mod+${(i + 1) % 10}`, `Mod+Num${(i + 1) % 10}`] })),
    { id: 'show_first_ten_text', name: mark('Option - Show text for first ten copy hot keys') },
    { id: 'show_clip_was_pasted', name: mark('Option - Show indicator a clip has been pasted') },
    { id: 'toggle_last_group', name: mark('Toggle Last Group Toggle') },
    { id: 'make_top_sticky', name: mark('Make Top Sticky Clip') },
    { id: 'make_last_sticky', name: mark('Make Last Sticky Clip') },
    { id: 'remove_sticky', name: mark('Remove Sticky Setting') },
    { id: 'paste_add_current_time', name: mark('Paste Add Current Time'), transform: 'add_current_time' },
    { id: 'import_clips', name: mark('Import Clip') },
    { id: 'global_hotkeys', name: mark('Global HotKeys') },
    { id: 'delete_clip_data', name: mark('Delete Clip Data') },
    { id: 'replace_top_sticky_clip', name: mark('Replace Top Sticky Clip') },
    { id: 'prompt_send_to_friend', name: mark('Prompt send to friend') },
    { id: 'import_file_contents', name: mark('Save copied file (cf_hdrop) contents into Ditto') },
    { id: 'toggle_clipboard_connection', name: mark('Toggle clipboard connection') },
    { id: 'move_selection_up', name: mark('Move Selection Up'), repeat: true },
    { id: 'move_selection_down', name: mark('Move Selection Down'), repeat: true },
    { id: 'toggle_description_word_wrap', name: mark('Toggle Description Word Wrap') },
    { id: 'apply_last_search', name: mark('Apply Last Search') },
    { id: 'toggle_search_method', name: mark('Toggle Search Method') },
    { id: 'move_clip_last', name: mark('Move Clip Last') },
    { id: 'paste_dont_move_clip', name: mark("Paste, Don't Change Clip Order") },
    { id: 'paste_trim_white_space', name: mark('Paste, Trim White Space'), transform: 'trim_white_space' },
    { id: 'transparency_none', name: mark('Set Transparency None') },
    { id: 'transparency_5', name: mark('Set Transparency 5%') },
    { id: 'transparency_10', name: mark('Set Transparency 10%') },
    { id: 'transparency_15', name: mark('Set Transparency 15%') },
    { id: 'transparency_20', name: mark('Set Transparency 20%') },
    { id: 'transparency_25', name: mark('Set Transparency 25%') },
    { id: 'transparency_30', name: mark('Set Transparency 30%') },
    { id: 'transparency_35', name: mark('Set Transparency 35%') },
    { id: 'transparency_40', name: mark('Set Transparency 40%') },
    { id: 'transparency_toggle', name: mark('Toggle Transparency Enabled') },
    { id: 'transparency_increase', name: mark('Increase Transparency %') },
    { id: 'transparency_decrease', name: mark('Decrease Transparency %') },
    { id: 'paste_slugify', name: mark('Slugify'), transform: 'slugify' },
    { id: 'paste_invert_case', name: mark('Invert Case'), transform: 'invert_case' },
    { id: 'copy_selection', name: mark('Copy Selection'), keys: ['Mod+C'] },
    { id: 'force_close_window', name: mark('Force Close Window') },
    { id: 'refresh_list', name: mark('Refresh List'), keys: ['F5'] },
    { id: 'delete_all_non_used_clips', name: mark('Delete all non used clips') },
    { id: 'show_system_context_menu', name: mark('Show System Context Menu') },
    { id: 'set_drag_file_name', name: mark('Set Drag File Name'), keys: ['F4'] },
    { id: 'paste_camel_case', name: mark('Paste CamelCase'), transform: 'camel_case' },
    { id: 'paste_multi_image_horizontal', name: mark('Paste Multiple Images Horizontally') },
    { id: 'paste_multi_image_vertical', name: mark('Paste Multiple Images Vertically') },
    { id: 'paste_ascii_only', name: mark('Ascii Text Only'), transform: 'ascii_only' },
    ...Array.from({ length: 10 }, (_, i) => ({
      id: `paste_position_${i + 1}_plain_text`,
      name: mark('Paste Position {number} Plain Text Only'),
      values: { number: i + 1 },
      position: i,
      plain: true,
      keys: [`Mod+Shift+${(i + 1) % 10}`, `Mod+Shift+Num${(i + 1) % 10}`],
    })),
    { id: 'generate_guid', name: mark('Generate GUID') },
    { id: 'paste_posixify_paths', name: mark('Paste, Posixify Paths'), transform: 'posixify_paths' },
    { id: 'paste_as_image', name: mark('Paste as Image') },
    { id: 'show_starred_clips', name: mark('Show Starred Clips') },
  ];

  const SCRIPT = 'paste_script:';

  /**
   * The commands there are with these settings. Ditto lists each of its paste scripts as well,
   * after everything else; here it is those of the Special Paste menu, the ticked ones.
   */
  function commands(settings) {
    const onPaste = settings && settings.scripts && Array.isArray(settings.scripts.on_paste) ? settings.scripts.on_paste : [];
    const scripts = onPaste.filter((s) => s && s.active && typeof s.guid === 'string' && s.guid);
    return [...COMMANDS, ...scripts.map((s) => ({ id: SCRIPT + s.guid, script: s.guid, scriptName: String(s.name || '').trim() }))];
  }

  /** What a command is called in the user's language. */
  function nameOf(command) {
    if (command.script) return `${t('Paste Script')}: ${command.scriptName || t('Script without a name')}`;
    // A menu entry's "…" says that a dialog follows: it is not part of the name.
    return t(command.name, command.values).replace(/…(?=\p{Bidi_Control}*$)/u, '');
  }

  // ---- how a shortcut is written ----------------------------------------------------------

  const MODIFIERS = ['Mod', 'Ctrl', 'Alt', 'Shift', 'Super'];
  /** The clicks, as Ditto names them. */
  const CLICKS = new Map([['Click', mark('Click')], ['DoubleClick', mark('Double Click')], ['RightClick', mark('Right Click')], ['MiddleClick', mark('Middle Click')]]);
  /** Keys that type nothing. */
  const NAMED_KEYS = new Set([
    'Enter', 'Tab', 'Escape', 'Backspace', 'Delete', 'Insert', 'Home', 'End', 'PageUp', 'PageDown',
    'ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'ContextMenu', 'Pause', 'ScrollLock', ...CLICKS.keys(),
    ...Array.from({ length: 24 }, (_, i) => `F${i + 1}`),
  ]);
  /** Keys that type something, but are not written as the character they type. */
  const NAMED_CHARACTERS = new Set([
    'Space', 'Plus', 'NumAdd', 'NumSubtract', 'NumMultiply', 'NumDivide', 'NumDecimal',
    ...Array.from({ length: 10 }, (_, i) => `Num${i}`),
  ]);

  /** One character as it is written in a shortcut, or ''. */
  function characterKey(text) {
    if (text === ' ' || text === '\u00a0') return 'Space';
    if (text === '+') return 'Plus';
    if ([...text].length !== 1 || !/^[\p{L}\p{N}\p{P}\p{S}]$/u.test(text)) return '';
    const upper = text.toUpperCase();
    return [...upper].length === 1 ? upper : text;
  }

  /** One key with its modifiers as { mods, key, text }, or null. */
  function parsePress(text) {
    const parts = String(text).split('+');
    const last = parts.pop();
    const key = NAMED_KEYS.has(last) || NAMED_CHARACTERS.has(last) ? last : characterKey(last);
    if (!key) return null;
    const mods = new Set();
    for (const part of parts) {
      if (!MODIFIERS.includes(part)) return null;
      mods.add((part === 'Ctrl' && !isMac) || (part === 'Super' && isMac) ? 'Mod' : part);
    }
    return { mods, key, text: [...MODIFIERS.filter((m) => mods.has(m)), key].join('+') };
  }

  /** The one or two key presses of a shortcut, or null when it cannot be read. */
  function presses(keys) {
    if (typeof keys !== 'string' || keys.length > MAX_LENGTH) return null;
    const all = keys.split(' ').map(parsePress);
    return all.length <= 2 && all.every(Boolean) ? all : null;
  }

  /** A shortcut the way it is written on this system, or '' when it cannot be read or not be used. */
  function clean(keys) {
    const all = presses(keys);
    return all && all.every((press, i) => !reserved(press, i > 0)) ? all.map((press) => press.text).join(' ') : '';
  }

  const isClick = (text) => { const press = parsePress(text); return !!press && CLICKS.has(press.key); };
  /** Whether a shortcut begins with a click. */
  const beginsWithClick = (keys) => isClick(String(keys).split(' ')[0]);

  // ---- what a key press is ----------------------------------------------------------------

  const ON_US_KEYBOARD = {
    Backquote: '`', Minus: '-', Equal: '=', BracketLeft: '[', BracketRight: ']', Backslash: '\\',
    Semicolon: ';', Quote: "'", Comma: ',', Period: '.', Slash: '/',
  };
  const NUMPAD = { NumpadAdd: 'NumAdd', NumpadSubtract: 'NumSubtract', NumpadMultiply: 'NumMultiply', NumpadDivide: 'NumDivide', NumpadDecimal: 'NumDecimal' };

  /** What the key at a place of the keyboard types on a US keyboard, or ''. */
  const onUsKeyboard = (code) => (/^Key[A-Z]$/.test(code) ? code.slice(3) : ON_US_KEYBOARD[code] || '');

  /** The key of a key press as it is written in a shortcut, or '' for none (a modifier alone, say). */
  function keyOf(e) {
    const key = e.key || '';
    const code = e.code || '';
    if (e.isComposing || key === 'Process') return ''; // an input method is at work
    // The row of digits types other characters on many keyboards (and with Shift on most): the
    // place of the key counts. With Ctrl or ⌘ so does the keypad's, whatever Num Lock says.
    const digit = /^(Digit|Numpad)([0-9])$/.exec(code);
    if (digit && digit[1] === 'Digit') return digit[2];
    if (digit && (e.ctrlKey || e.metaKey || /^[0-9]$/.test(key))) return `Num${digit[2]}`;
    if (NAMED_KEYS.has(key)) return key;
    if (NUMPAD[code] && [...key].length === 1) return NUMPAD[code];
    if (code === 'Space' || key === ' ') return 'Space';
    const place = onUsKeyboard(code);
    if (isMac && e.altKey) {
      // Option changes what the key types. WebKit's keyCode still has the letter that is on it.
      const letter = e.keyCode >= 65 && e.keyCode <= 90 ? String.fromCharCode(e.keyCode) : '';
      return letter || place || characterKey(key);
    }
    if (key === 'Dead' || key === 'Unidentified') return place;
    // On a keyboard of another alphabet "Ctrl+Я" is meant as the letter at that place. (Some keys
    // type two letters, or a sign that goes with one.)
    if (place && /^[\p{L}\p{M}]+$/u.test(key) && !/\p{Script=Latin}/u.test(key)) return place;
    return characterKey(key);
  }

  /** The modifiers of a key press or a click, as they are written in a shortcut. */
  function modifiersOf(e) {
    const mods = [];
    if (isMac ? e.metaKey : e.ctrlKey) mods.push('Mod');
    if (isMac && e.ctrlKey) mods.push('Ctrl');
    if (e.altKey) mods.push('Alt');
    if (e.shiftKey) mods.push('Shift');
    if (!isMac && e.metaKey) mods.push('Super');
    return mods;
  }

  /** A click as it is written in a shortcut ("Shift+DoubleClick"). */
  function clickOf(e, click) {
    // With the Control key a click is the right one of a Mac.
    const own = modifiersOf(e).filter((m) => !(isMac && m === 'Ctrl' && click === 'RightClick' && e.button === 0));
    return [...own, click].join('+');
  }

  /** A key press as it is written in a shortcut ("Mod+Shift+E"), or '' when it is none. */
  function pressOf(e) {
    // AltGr types characters. Windows reports it as Ctrl and Alt.
    if (!isMac && typeof e.getModifierState === 'function' && e.getModifierState('AltGraph') && [...(e.key || '')].length === 1) return '';
    const key = keyOf(e);
    return key ? [...modifiersOf(e), key].join('+') : '';
  }

  // ---- the keys that are fixed ------------------------------------------------------------

  const has = (press, ...mods) => mods.some((m) => press.mods.has(m));
  /** Whether a key is pressed with these modifiers at most. */
  const only = (press, ...mods) => [...press.mods].every((m) => mods.includes(m));
  /** Whether a key press types a character. Option does on a Mac, and Alt with the keypad on Windows. */
  function types(press) {
    if (!NAMED_KEYS.has(press.key)) return only(press, 'Shift', ...(isMac || /^Num[0-9]$/.test(press.key) ? ['Alt'] : []));
    return false;
  }
  const MOD = isMac ? '⌘' : 'Ctrl+';

  // What always does the same and cannot be assigned: otherwise one could get to a point where
  // the window cannot be searched, pasted from or closed any more. `keys` are shown to people,
  // `is` recognises them and `command` is the command they carry out (`press` is what a menu shows
  // for it). popup.js has what they do (fixedKey), or the browser does it (typing and editing).
  // After the first key of a shortcut of two, only those that are fixed `throughout` still are.
  const FIXED = [
    { keys: () => t('Letters, digits and other characters'), what: mark('Search'), is: types },
    { keys: () => 'Enter', what: mark('Paste the selected clip(s)'), command: 'paste_selected', press: 'Enter', is: (p) => p.key === 'Enter' && only(p) },
    {
      keys: () => '↑ ↓ PgUp PgDn Home End',
      what: mark('Move the selection'),
      is: (p) => (/^(Arrow(Up|Down)|Page(Up|Down))$/.test(p.key) && only(p, 'Shift')) || (/^(Home|End)$/.test(p.key) && only(p, 'Mod', 'Shift')),
    },
    { keys: () => t('Shift+↑ / Shift+↓, Shift/Ctrl+click'), what: mark('Select several clips (pasted together)'), is: () => false },
    { keys: () => 'Delete', what: mark('Delete the selected clip(s)'), command: 'delete_selected', press: 'Delete', is: (p) => p.key === 'Delete' && only(p) },
    {
      keys: () => `← → ${isMac ? '⌫' : 'Backspace'} ${MOD}X ${MOD}V ${MOD}Z`,
      what: mark('Edit the text in the search box'),
      is: (p) => /^Arrow(Left|Right)$/.test(p.key) || (p.key === 'Backspace' && only(p, 'Shift'))
        || ['Mod+X', 'Mod+V', 'Mod+Z', 'Mod+Shift+Z', 'Shift+Insert', ...(isMac ? [] : ['Mod+Y'])].includes(p.text),
    },
    { keys: () => 'Esc', what: mark('Clear the search, then close'), command: 'close_window', press: 'Escape', throughout: true, is: (p) => p.key === 'Escape' && only(p) },
    { keys: () => 'Tab', what: mark('Go to the next control'), throughout: true, is: (p) => p.key === 'Tab' },
    { keys: () => keyLabel('ContextMenu'), what: mark('Show Context Menu'), command: 'show_context_menu', throughout: true, is: (p) => p.key === 'ContextMenu' },
    {
      keys: () => `${MOD}+ ${MOD}-`,
      what: mark('Interface Size'),
      throughout: true,
      is: (p) => has(p, 'Mod') && !has(p, 'Alt') && ['Plus', '=', '-', '_', 'NumAdd', 'NumSubtract'].includes(p.key),
    },
    // Not shown: the system has them before any program.
    { keys: () => '', what: mark('Used by the system'), hidden: true, throughout: true, is: (p) => p.text === 'Alt+Space' || (!isMac && p.text === 'Alt+F4') },
  ];

  /** The entry of FIXED that a key press belongs to, or null. */
  function reserved(press, second = false) {
    return FIXED.find((fixed) => (!second || fixed.throughout) && fixed.is(press)) || null;
  }

  /** What a key press is for: 'types' a character, is 'fixed' otherwise, or can be assigned (''). */
  function kindOf(text) {
    const press = parsePress(text);
    const fixed = press && reserved(press);
    return !fixed ? '' : fixed.is === types ? 'types' : 'fixed';
  }

  /** Why a key press cannot be used in a shortcut, in words, or ''. */
  function problem(text, second = false) {
    const press = parsePress(text);
    if (!press) return t('This key cannot be used in a shortcut.');
    const fixed = reserved(press, second);
    if (!fixed) return '';
    if (fixed.is === types) return t('{keys} types a character into the search box. Add {modifier} or take a function key.', { keys: inText(display(text)), modifier: inText(isMac ? '⌘' : 'Ctrl') });
    return t('{keys} is fixed and cannot be assigned ({what}).', { keys: inText(display(text)), what: t(fixed.what) });
  }

  /**
   * The shortcuts that also mean something in the search box. They keep doing that while they
   * have something to work on: 'erase' while there is text in the box, 'select' while there is
   * and the caret is in it, 'copy' while some of it is selected.
   */
  function editing(text) {
    const press = parsePress(text);
    if (!press) return '';
    if (/^(Backspace|Delete)$/.test(press.key) && has(press, 'Mod', 'Ctrl', 'Alt')) return 'erase';
    if (press.text === 'Mod+A') return 'select';
    return ['Mod+C', 'Mod+Shift+C', 'Mod+Insert'].includes(press.text) ? 'copy' : '';
  }

  /**
   * Default keys that a browser has a use for as well: it would load the page again, or look for
   * something in it. They do nothing when they are taken away from their commands.
   */
  const BROWSER_KEYS = new Set(['F3', 'Shift+F3', 'F5', 'F7', 'Mod+F', 'Mod+G']);

  // ---- the keys each command has ----------------------------------------------------------

  const keyboard = (settings) => (settings && settings.quick_paste_keyboard && typeof settings.quick_paste_keyboard === 'object' ? settings.quick_paste_keyboard : {});
  const savedKeys = (settings) => (keyboard(settings).keys && typeof keyboard(settings).keys === 'object' && !Array.isArray(keyboard(settings).keys) ? keyboard(settings).keys : {});
  const same = (a, b) => a.length === b.length && a.every((keys, i) => keys === b[i]);

  /** The keys a command has by default, the way they are written on this system. */
  const defaults = (command) => (command.keys || []).map(clean);

  /** A list of shortcuts as it is used, or null when something in it is damaged. */
  function cleanList(list) {
    if (!Array.isArray(list)) return null;
    const keys = list.slice(0, MAX_KEYS).map(clean);
    return keys.every((k) => k && !beginsWithClick(k)) ? [...new Set(keys)] : null;
  }

  // The shortcuts that begin with a click have a place of their own (settings.hotkeys_more.mouse):
  // what an earlier version has kept of a command's keys says nothing about its clicks.
  const savedClicks = (settings) => { const saved = settings && settings.hotkeys_more && settings.hotkeys_more.mouse; return saved && typeof saved === 'object' && !Array.isArray(saved) ? saved : {}; };
  const defaultClicks = (command) => (command.mouse || []).map(clean);

  function cleanClicks(list) {
    if (!Array.isArray(list)) return null;
    const clicks = list.slice(0, MAX_CLICKS).map(clean);
    return clicks.every((c) => c && beginsWithClick(c)) ? [...new Set(clicks)] : null;
  }

  /** The shortcuts of a command that begin with a click. */
  const clicksOf = (settings, command) => cleanClicks(savedClicks(settings)[command.id]) || defaultClicks(command);

  /** The shortcuts of a command: what the settings say or, if they say nothing that can be used, the defaults. */
  function keysOf(settings, command) {
    return cleanList(savedKeys(settings)[command.id]) || defaults(command);
  }

  /** All of them, with keys and with clicks. */
  const allOf = (settings, command) => [...keysOf(settings, command), ...clicksOf(settings, command)];

  /** The shortcuts of every command: id -> list. */
  const bindings = (settings) => new Map(commands(settings).map((command) => [command.id, allOf(settings, command)]));

  /** Whether a command has its default keys and clicks. */
  const isDefault = (settings, command) => same(keysOf(settings, command), defaults(command)) && same(clicksOf(settings, command), defaultClicks(command));

  /** `settings.quick_paste_keyboard` with other shortcuts for a command. Defaults are not kept: they may change. */
  function assign(settings, command, list) {
    const keys = { ...savedKeys(settings) };
    const next = cleanList(list.filter(Boolean)) || [];
    if (same(next, defaults(command))) delete keys[command.id];
    else keys[command.id] = next;
    return { ...keyboard(settings), keys: Object.fromEntries(Object.entries(keys).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0))) };
  }

  /** `settings.hotkeys_more.mouse` with other clicks for a command. */
  function assignClicks(settings, command, list) {
    const clicks = { ...savedClicks(settings) };
    const next = cleanClicks(list.filter(Boolean)) || [];
    if (same(next, defaultClicks(command))) delete clicks[command.id];
    else clicks[command.id] = next;
    return Object.fromEntries(Object.entries(clicks).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)));
  }

  /** `settings.quick_paste_keyboard` with the defaults for every command. */
  const resetAll = (settings) => ({ ...keyboard(settings), keys: {} });

  /** How long the second key of a shortcut is waited for, in milliseconds. */
  function timeout(settings) {
    const ms = keyboard(settings).double_keystroke_timeout_ms;
    return Number.isFinite(ms) ? Math.min(TIMEOUT_MS.max, Math.max(TIMEOUT_MS.min, Math.round(ms))) : TIMEOUT_MS.default;
  }

  // ---- conflicts --------------------------------------------------------------------------

  /** A global hot key ("Ctrl+Shift+KeyV") as it would be written as a shortcut, or ''. */
  function fromAccelerator(accelerator) {
    const parts = String(accelerator || '').split('+');
    const code = parts.pop();
    const digit = /^(Digit|Numpad)([0-9])$/.exec(code);
    const key = digit ? `${digit[1] === 'Digit' ? '' : 'Num'}${digit[2]}` : onUsKeyboard(code) || NUMPAD[code] || code;
    const press = parsePress([...parts, key].join('+'));
    return press ? press.text : '';
  }

  /**
   * The global hot keys in the settings that go before the shortcuts of the window: shortcut -> what
   * it is for. While the window is in front the others are keys like any other (Ditto:
   * m_bUnRegisterOnShowDitto), save those that put the selected clip in a copy buffer.
   */
  function globalKeys(settings) {
    const out = new Map();
    const add = (accelerator, name) => {
      const keys = fromAccelerator(accelerator);
      if (keys && !out.has(keys)) out.set(keys, name);
    };
    const s = settings || {};
    const more = s.hotkeys_more || {};
    for (const keys of [s.hotkey_activate, more.activate_2, more.activate_3]) add(keys, t('Open Ditto-RS'));
    add(more.save_clipboard, t('Save Current Clipboard'));
    add(more.copy_and_save_clipboard, t('Copy And Save Current Clipboard'));
    const buffers = s.copy_buffers && Array.isArray(s.copy_buffers.buffers) ? s.copy_buffers.buffers : [];
    buffers.slice(0, 3).forEach((buffer, i) => add(buffer && buffer.copy_hotkey, t('Copy Buffer {number}', { number: i + 1 })));
    return out;
  }

  /**
   * What stands in the way of the shortcuts: id -> list of { keys, kind, ... }. The kinds are
   *   'same'    another command has the same keys: `other`. `winner` is the one that gets them
   *             (as in Ditto, the one that comes last in its order).
   *   'waits'   the keys are the first key of another command's shortcut: `other`, `longer`. They
   *             work once the second key has not come in time.
   *   'delays'  the other way round: `other`, `shorter`.
   *   'global'  the keys are a global hot key, which goes first: `name`.
   */
  function conflicts(settings) {
    const all = bindings(settings);
    const found = new Map();
    const note = (id, conflict) => found.set(id, [...(found.get(id) || []), conflict]);
    const order = [...all.keys()];
    const entries = order.flatMap((id) => all.get(id).map((keys) => ({ id, keys })));
    const byKeys = new Map();
    const byFirst = new Map();
    for (const entry of entries) {
      byKeys.set(entry.keys, [...(byKeys.get(entry.keys) || []), entry.id]);
      const [first, second] = entry.keys.split(' ');
      if (second) byFirst.set(first, [...(byFirst.get(first) || []), entry]);
    }
    const global = globalKeys(settings);
    for (const { id, keys } of entries) {
      const ids = byKeys.get(keys);
      for (const other of ids) if (other !== id) note(id, { keys, kind: 'same', other, winner: ids[ids.length - 1] });
      const [first, second] = keys.split(' ');
      if (second) for (const other of byKeys.get(first) || []) note(id, { keys, kind: 'delays', other, shorter: first });
      else for (const longer of byFirst.get(keys) || []) note(id, { keys, kind: 'waits', other: longer.id, longer: longer.keys });
      if (global.has(first)) note(id, { keys, kind: 'global', name: global.get(first), press: first });
      else if (second && global.has(second)) note(id, { keys, kind: 'global', name: global.get(second), press: second });
    }
    return found;
  }

  // ---- which command a key press means ----------------------------------------------------

  /** With a digit Ctrl and ⌘ (or the Windows key) have always meant the same. */
  function digitAlias(press) {
    if (!/^(Num)?[0-9]$/.test(press.key) || !has(press, 'Ctrl', 'Super') || has(press, 'Alt')) return '';
    return ['Mod', ...(has(press, 'Shift') ? ['Shift'] : []), press.key].join('+');
  }

  /**
   * Finds the commands for key presses, one after the other. `press(text, repeated)` answers
   *   null                 the key is no shortcut
   *   { run: id }          carry out this command
   *   { run: null }        a shortcut, but there is nothing to do: the key is held down
   *   { wait: ms }         the first key of a shortcut of two: call expire() when the time is up
   *   { run: id, late: true }  the wait for a second key has ended with another key. It was the
   *                        first key's command that was meant; this key is used up by it.
   */
  function createMatcher() {
    let single = new Map();
    let double = new Map();
    let starts = new Set();
    let repeats = new Set();
    let wait = TIMEOUT_MS.default;
    let first = '';

    function load(settings) {
      single = new Map();
      double = new Map();
      starts = new Set();
      first = '';
      wait = timeout(settings);
      const all = commands(settings);
      repeats = new Set(all.filter((command) => command.repeat).map((command) => command.id));
      for (const command of all) {
        for (const keys of allOf(settings, command)) {
          const [start, second] = keys.split(' ');
          if (second) {
            double.set(keys, command.id);
            starts.add(start);
          } else {
            single.set(keys, command.id);
          }
        }
      }
      for (const command of all.filter((c) => c.shiftToo)) {
        for (const keys of keysOf(settings, command)) {
          const press = keys.includes(' ') ? null : parsePress(keys);
          if (!press || !/^F[0-9]+$/.test(press.key) || has(press, 'Shift')) continue;
          const shifted = parsePress(['Shift', ...press.mods, press.key].join('+')).text;
          if (!single.has(shifted) && !starts.has(shifted)) single.set(shifted, command.id);
        }
      }
    }

    function press(text, repeated = false) {
      const key = parsePress(text);
      if (!key) return null;
      if (first) {
        if (repeated) return { run: null };
        const start = first;
        first = '';
        const id = double.get(`${start} ${key.text}`) || double.get(`${start} ${digitAlias(key)}`);
        if (id) return { run: id };
        // A click that is not the second press has nothing to do with it: the wait goes on.
        if (CLICKS.has(key.key)) {
          first = start;
          return null;
        }
        // Esc calls the wait off.
        if (key.key === 'Escape' && !key.mods.size) return { run: null };
        if (single.has(start)) return { run: single.get(start), late: true };
      }
      const known = (name) => starts.has(name) || single.has(name);
      const alias = digitAlias(key);
      const name = known(key.text) || !alias ? key.text : alias;
      if (starts.has(name)) {
        if (repeated) return { run: null };
        first = name;
        return { wait };
      }
      const id = single.get(name);
      if (!id) return null;
      return { run: repeated && !repeats.has(id) ? null : id };
    }

    /** No second key came: the command of the first key alone, or null. */
    function expire() {
      const id = first ? single.get(first) || null : null;
      first = '';
      return id;
    }

    return {
      load,
      press,
      expire,
      cancel() { first = ''; },
      get waiting() { return first; },
    };
  }

  // ---- how a shortcut is shown ------------------------------------------------------------

  const KEY_LABELS = {
    Escape: 'Esc', Delete: 'Del', Insert: 'Ins', PageUp: 'PgUp', PageDown: 'PgDn', Backspace: isMac ? '⌫' : 'Backspace',
    ArrowUp: '↑', ArrowDown: '↓', ArrowLeft: '←', ArrowRight: '→', ContextMenu: 'Menu',
    Plus: '+', NumAdd: 'Num +', NumSubtract: 'Num -', NumMultiply: 'Num *', NumDivide: 'Num /', NumDecimal: 'Num .',
  };
  // In the order each system writes them.
  const MODIFIER_LABELS = isMac
    ? [['Ctrl', '⌃'], ['Alt', '⌥'], ['Shift', '⇧'], ['Mod', '⌘']]
    : [['Mod', 'Ctrl'], ['Alt', 'Alt'], ['Shift', 'Shift'], ['Super', 'Win']];
  const keyLabel = (key) => (CLICKS.has(key) ? t(CLICKS.get(key)) : KEY_LABELS[key] || key.replace(/^Num([0-9])$/, 'Num $1'));

  /**
   * Keys inside a sentence. They keep their order where the words run from right to left: an
   * isolate around them says so, and in other languages there is nothing to say.
   */
  const inText = (keys) => (D.i18n.direction === 'rtl' ? `\u2066${keys}\u2069` : keys);

  /** A shortcut for people: "Ctrl+Shift+E", "⇧⌘E", "Ctrl+K - Ctrl+C" (Ditto puts the dash between two keys). */
  function display(keys) {
    const all = presses(keys);
    if (!all) return '';
    return all.map(({ mods, key }) => {
      const parts = MODIFIER_LABELS.filter(([m]) => mods.has(m)).map(([, label]) => label);
      // A symbol and a word: "⇧Click" reads as one, "⇧ Click" does not.
      return isMac && !CLICKS.has(key) ? parts.join('') + keyLabel(key) : isMac ? [parts.join(''), keyLabel(key)].filter(Boolean).join(' ') : [...parts, keyLabel(key)].join('+');
    }).join(' - ');
  }

  /** A shortcut for screen readers, which skip the symbols of a Mac and most punctuation. */
  function spoken(keys) {
    const all = presses(keys);
    if (!all) return '';
    const words = { Ctrl: t('Control'), Alt: t('Option'), Shift: t('Shift'), Mod: t('Command') };
    const signs = { ',': t('comma'), '.': t('full stop'), ';': t('semicolon'), "'": t('apostrophe'), '`': t('backquote') };
    return all.map(({ mods, key }) => {
      const parts = MODIFIER_LABELS.filter(([m]) => mods.has(m)).map(([m, label]) => (isMac ? words[m] : label));
      return [...parts, signs[key] || (key === 'Backspace' ? 'Backspace' : keyLabel(key))].join(' ');
    }).join(', ');
  }

  /** A shortcut as the accelerator of a native menu entry, or '' when a menu cannot show it. */
  function accelerator(keys) {
    const all = presses(keys);
    if (!all || all.length > 1) return '';
    const [{ mods, key }] = all;
    if (mods.has('Super')) return '';
    let name = '';
    if (/^([A-Z0-9]|F([1-9]|1[0-9]|2[0-4]))$/.test(key) || /^(Enter|Escape|Space|Backspace|Delete|Insert|Home|End|PageUp|PageDown|Arrow(Up|Down|Left|Right))$/.test(key)) name = key;
    else if (key === ',') name = 'Comma';
    else if (Object.values(ON_US_KEYBOARD).includes(key)) name = key;
    if (!name) return '';
    return [...MODIFIERS.filter((m) => mods.has(m)).map((m) => (m === 'Mod' && isMac ? 'Cmd' : m === 'Mod' ? 'Ctrl' : m)), name].join('+');
  }

  /** The shortcut that stands beside a command in a menu: the key that always does it, if there is one, or else its first. */
  function menuKeys(settings, command) {
    const own = allOf(settings, command)[0] || '';
    const fixed = FIXED.find((f) => f.command === command.id && f.press);
    // The keyboard of most Macs has no Del.
    return !fixed || (isMac && fixed.press === 'Delete' && own) ? own : fixed.press;
  }

  /** A text without the keys in brackets at its end: "Close (F3 or Esc)" in any language. */
  const withoutKeys = (text) => text.replace(/\s*\([^()]*\)(?=\p{Bidi_Control}*$)/u, '');

  /**
   * What a button says under the mouse: `text` and, in brackets, the keys of a command, and
   * `more` keys that do the same. A text that is `named` has the default keys in it already: it
   * is taken as it is while the command has them.
   */
  function titleWithKeys(settings, command, text, { named = false, more = [] } = {}) {
    if (named && isDefault(settings, command)) return text;
    const keys = [...allOf(settings, command).map(display), ...more];
    const words = named ? withoutKeys(text) : text;
    return keys.length ? `${words} (${keys.join(', ')})` : words;
  }

  /**
   * The text and the accelerator of a menu entry that has a shortcut. What a menu cannot show as
   * an accelerator stands behind the label: after a tab on Windows, where that is how menus are
   * written (and Ditto's are), in brackets elsewhere.
   */
  function menuEntry(text, keys, os) {
    const native = accelerator(keys);
    if (native) return { text, accelerator: native };
    const shown = display(keys).replace(/&/g, '&&');
    if (!shown) return { text };
    return { text: os === 'windows' ? `${text}\t${shown}` : `${text}  (${shown})` };
  }

  D.shortcuts = {
    MAX_KEYS, MAX_CLICKS, TIMEOUT_MS, FIXED, BROWSER_KEYS, CLICKS,
    commands, nameOf, presses, clean, pressOf, problem, editing, kindOf, isClick, beginsWithClick, clickOf, fromAccelerator,
    keysOf, defaults, clicksOf, defaultClicks, allOf, bindings, isDefault, assign, assignClicks, resetAll, timeout,
    conflicts, createMatcher, display, inText, spoken, accelerator, menuKeys, menuEntry, titleWithKeys,
  };
})();
