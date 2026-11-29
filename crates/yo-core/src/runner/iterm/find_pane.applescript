-- The iTerm2 sessions yo marked as running a session (argument 1, its ledger
-- key, in user.yoSession), one per line: its unique id, a tab character, its
-- terminal, another, then its tab as "<window id>/<tab id>". The mark is the
-- session's own, so it stays with it when its tab moves, and goes when it
-- closes. See focus.applescript for why the loops walk `(get windows)`.
on run argv
  set want to item 1 of argv
  set out to ""
  tell application "iTerm2"
    repeat with ww in (get windows)
      repeat with tt in (get tabs of ww)
        repeat with ss in (get sessions of tt)
          set mark to ""
          try
            tell ss
              set v to variable named "user.yoSession"
              if v is not missing value then set mark to (v as text)
            end tell
          end try
          if mark is want then
            set tabRef to ""
            try
              tell ss
                set tabRef to ((variable named "tab.window.id") as text) & "/" & ((variable named "tab.id") as text)
              end tell
            end try
            set out to out & (unique ID of ss) & (character id 9) & (tty of ss) & (character id 9) & tabRef & linefeed
          end if
        end repeat
      end repeat
    end repeat
  end tell
  return out
end run
