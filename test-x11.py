import subprocess
import tkinter as tk

root = tk.Tk()
entry = tk.Entry(root)
entry.pack()
root.update()
entry.focus_force()
root.update()
proc = subprocess.Popen(["cargo", "test", "--offline", "virtual_screen", "--", "--ignored"])
def check():
    if proc.poll() is None:
        root.after(50, check)
    else:
        root.after(300, root.quit)
check()
root.mainloop()
print(repr(entry.get()))
assert proc.returncode == 0 and entry.get() == "What's new? Café! PR #517 in demo-app."
