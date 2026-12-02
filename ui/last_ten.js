// "Use currently selected group in Ditto's UI for last ten copies": the program is told which group
// this window has open, for the global hot keys of the paste positions (app/src/last_ten.rs). Ditto
// keeps that in one place (theApp.m_GroupID). When it hides the window it takes it back to the top
// level or to the group the window was in before (CQPasteWnd::HideQPasteWindow). This window does
// that when it is opened next (hotkey_extras.js, window_look.js), so where it will be then is said
// now as well. popup.js only calls in here and works without it.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen } = D;
  const MAIN = { kind: 'main' };
  const groupOf = (scope) => (scope && scope.kind === 'group' ? scope.id : null);

  /** `ctx` is what is used of popup.js: its state `S` and hotkey_extras.js's part of it (`X`) if it is there. */
  function attach({ S, X }) {
    let told = '';

    const exists = (scope) => scope.kind !== 'group' || S.groups.some((g) => g.id === scope.id);

    /** Where the window is once it has been hidden: what the start of popup.js's onShown makes of it. */
    function afterHiding() {
      let scope = S.scope;
      const back = X && X.returnsTo ? X.returnsTo() : null;
      if (back && exists(back)) scope = back;
      const look = S.settings && S.settings.window;
      if (!look) return scope;
      const before = D.windowLook && D.windowLook.returnsTo ? D.windowLook.returnsTo() : null;
      if (scope.kind === 'group' && look.revert_to_top_group) return MAIN;
      if (before) return exists(before) ? before : MAIN;
      return scope;
    }

    /** Say it, if it is not what was said last. */
    function tell() {
      const now = { shown: groupOf(S.scope), hidden: groupOf(afterHiding()) };
      const said = JSON.stringify(now);
      if (said === told) return;
      told = said;
      Promise.resolve(invoke('window_group', now)).catch(() => { told = ''; });
    }

    // Besides the list being filled: the window being opened, the options, groups that are gone.
    const soon = () => { setTimeout(tell, 0); };
    listen('popup-shown', soon);
    listen('settings-changed', soon);
    listen('groups-changed', soon);
    return { tell };
  }

  D.lastTen = { attach };
})();
