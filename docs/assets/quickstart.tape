Output "/work/quickstart.gif"
Set Shell bash
Set Width 900
Set Height 520
Set FontSize 16
Set Padding 12
Set Framerate 10
Set TypingSpeed 45ms
Set WaitTimeout 60s
Hide
Type `tmux attach -t recording`
Enter
Wait+Screen /── you/
Sleep 1s
Show
Sleep 3s
Type `iof flag create new-greeting`
Sleep 500ms
Enter
Wait+Screen /"name": "new\-greeting"/
Sleep 1500ms
Type `iof flag set new-greeting on`
Sleep 500ms
Enter
Wait+Screen /greeting: hello, this is the new greeting/
Sleep 3s
Type `iof device show linux-1 | grep -E '"(name|pending|state)"'`
Sleep 500ms
Enter
Wait+Screen /"state": "confirmed"/
Sleep 5s
