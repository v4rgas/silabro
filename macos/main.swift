import AppKit
import Carbon
import AVFoundation
import ServiceManagement

let defaults = UserDefaults.standard
let original = (try? String(contentsOf:Bundle.main.url(forResource:"default-prompt",withExtension:"txt") ?? URL(fileURLWithPath:"/dev/null"),encoding:.utf8)) ?? ""
let languages: [(code:String,name:String)] = {
    guard let url=Bundle.main.url(forResource:"languages",withExtension:"txt"),
          let text=try? String(contentsOf:url,encoding:.utf8) else{return []}
    return text.split(separator:"\n").map { line in
        let parts=line.split(separator:" ",maxSplits:1)
        return (String(parts[0]),String(parts[1]))
    }
}()
var preferredLanguages:Set<String> {
    Set(defaults.stringArray(forKey:"preferredLanguages") ?? [defaults.string(forKey:"language") ?? "auto"])
}
/// The saved settings, or nil when there is no Groq key.
func savedGroq(_ mode:Mode) throws -> Groq? {
    guard let key=try Secret.get() else{return nil}
    let codes=preferredLanguages
    let selected=languages.filter { codes.contains($0.code) }
    return Groq(key:key,language:selected.count == 1 ? selected[0].code : nil,
                prompt:defaults.string(forKey:"prompt") ?? original,
                rules:try OutputRules(defaults.string(forKey:"outputRules") ?? ""),mode:mode)
}
/// `Silabro --transcribe` transcribes standard input for another program.
/// Reads 16 kHz mono signed 16-bit little-endian PCM until end of file and prints
/// the text. Empty input only checks the setup. Never opens a dialog.
func transcribeInput() -> Never {
    func fail(_ error:Error) -> Never {
        FileHandle.standardError.write(Data((error.localizedDescription+"\n").utf8))
        exit(1)
    }
    do {
        guard let groq=try savedGroq(.transcribe) else{
            throw Failure.message("No Groq API key. Open the Silabro menu → Groq API key.")
        }
        let pcm=FileHandle.standardInput.readDataToEndOfFile()
        guard pcm.count % 2 == 0 else{throw Failure.message("Expected 16-bit PCM on standard input")}
        if pcm.isEmpty {exit(0)}
        Task.detached {
            do {
                let text=try await groq.transcribe(pcm)
                if !text.isEmpty {print(text)}
                exit(0)
            }catch{fail(error)}
        }
    }catch{fail(error)}
    dispatchMain()
}
let masks:[(NSEvent.ModifierFlags,UInt32,String)] = [
    (.control,UInt32(controlKey),"⌃"),(.option,UInt32(optionKey),"⌥"),
    (.shift,UInt32(shiftKey),"⇧"),(.command,UInt32(cmdKey),"⌘")
]
func modifiers(_ flags:NSEvent.ModifierFlags) -> UInt32 {
    masks.reduce(0) { $0 | (flags.contains($1.0) ? $1.1 : 0) }
}

func present(_ title:String,_ detail:String,_ input:NSView? = nil,reset:Bool = false)->NSApplication.ModalResponse {
    let dialog=NSAlert()
    dialog.messageText=title
    dialog.informativeText=detail
    dialog.accessoryView=input
    dialog.addButton(withTitle:input == nil ? "OK" : "Save")
    if input != nil {dialog.addButton(withTitle:"Cancel")}
    if reset {dialog.addButton(withTitle:"Restore default")}
    NSApp.activate(ignoringOtherApps:true)
    if let input=input { dialog.window.initialFirstResponder=(input as? NSScrollView)?.documentView ?? input }
    return dialog.runModal()
}

final class Silabro:NSObject, NSApplicationDelegate, NSMenuDelegate {
    let item = NSStatusBar.system.statusItem(withLength:NSStatusItem.squareLength)
    let overlay = Overlay()
    let mic = Microphone()
    var target:pid_t = 0
    var recording=false, pending=false, held=false
    var started = Date()
    var timer:Timer?
    var hotkey:EventHotKeyRef?
    var session:Groq?
    var code = UInt32(defaults.object(forKey:"code") as? Int ?? kVK_Space)
    var mods = UInt32(defaults.object(forKey:"mods") as? Int ?? controlKey)
    var shortcut:String {defaults.string(forKey:"shortcut") ?? "⌃Space"}
    var updateRunning=false
    var updateLabel="Check for updates now"
    let updateScript=FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".local/share/silabro/source/install.sh")
    var restart=false

    func applicationDidFinishLaunching(_ notification:Notification){
        let menu=NSMenu()
        menu.delegate=self
        item.menu=menu
        idle()
        var specs = [EventTypeSpec(eventClass: OSType(kEventClassKeyboard),eventKind:UInt32(kEventHotKeyPressed)),
                     EventTypeSpec(eventClass: OSType(kEventClassKeyboard),eventKind:UInt32(kEventHotKeyReleased))]
        InstallEventHandler(GetApplicationEventTarget(), { _,event,context in
            guard let context=context, let event=event else {return OSStatus(eventNotHandledErr)}
            let app=Unmanaged<Silabro>.fromOpaque(context).takeUnretainedValue()
            if GetEventKind(event)==UInt32(kEventHotKeyPressed){app.press()}else{app.releaseKey()}
            return noErr
        },2,&specs,Unmanaged.passUnretained(self).toOpaque(),nil)
        if !bind(code,mods){fail("Control + Space may be in use by Input Sources. Change it in System Settings or choose another shortcut.")}
        Timer.scheduledTimer(withTimeInterval:21600,repeats:true){[weak self] _ in self?.checkUpdates()}
        DispatchQueue.main.asyncAfter(deadline:.now()+30){self.checkUpdates()}
    }

    func bind(_ key:UInt32,_ flags:UInt32)->Bool {
        var replacement:EventHotKeyRef?
        let id=EventHotKeyID(signature:0x59415052,id:1)
        guard RegisterEventHotKey(key,flags,id,GetApplicationEventTarget(),0,&replacement)==noErr else{return false}
        if let old=hotkey {UnregisterEventHotKey(old)}
        hotkey=replacement
        code=key; mods=flags
        return true
    }

    func menuNeedsUpdate(_ menu:NSMenu) {
        menu.removeAllItems()
        func add(_ name:String,_ action:Selector,_ checked:Bool?=nil){
            let row=menu.addItem(withTitle:name,action:action,keyEquivalent:"")
            row.target=self
            if let checked=checked {
                row.onStateImage=NSImage(systemSymbolName:"checkmark.square",accessibilityDescription:"On")
                row.offStateImage=NSImage(systemSymbolName:"square",accessibilityDescription:"Off")
                row.state=checked ? .on : .off
            }
        }
        add("Shortcut…     "+shortcut,#selector(choose))
        add("Formatting prompt…",#selector(editPrompt))
        add("Output rules…",#selector(editRules))
        add("Groq API key…",#selector(editKey))
        add("Dictation language…",#selector(selectLanguages))
        menu.addItem(.separator())
        let dictation=Usage.load(.dictation), transcribe=Usage.load(.transcribe)
        add("Today     "+(dictation.today+transcribe.today).line,#selector(details))
        add("All time  "+(dictation.total+transcribe.total).line,#selector(details))
        add("Transcribe  "+transcribe.total.line,#selector(details))
        menu.addItem(.separator())
        add("Start at login",#selector(login),SMAppService.mainApp.status == .enabled)
        if FileManager.default.isExecutableFile(atPath:updateScript.path) {
            add(updateLabel,#selector(updateNow))
            add("Automatic updates",#selector(toggleUpdates),!defaults.bool(forKey:"updatesOff"))
        }
        add("Quit Silabro",#selector(quit))
    }

    @objc func selectLanguages(){
        let scroll=NSScrollView(frame:NSRect(x:0,y:0,width:300,height:288))
        scroll.hasVerticalScroller=true
        let list=NSView(frame:NSRect(x:0,y:0,width:270,height:24*CGFloat(languages.count)))
        let codes=preferredLanguages
        let boxes=languages.enumerated().map { index,language in
            let box=NSButton(checkboxWithTitle:language.name,target:nil,action:nil)
            box.state=codes.contains(language.code) ? .on : .off
            box.frame=NSRect(x:4,y:list.frame.height-24*CGFloat(index+1),width:260,height:24)
            list.addSubview(box)
            return box
        }
        scroll.documentView=list
        list.scroll(NSPoint(x:0,y:list.frame.height-scroll.contentSize.height))
        if present("Dictation language","Select one language to set it. Zero or multiple selections use automatic detection.",scroll) == .alertFirstButtonReturn {
            let selected=zip(languages,boxes).compactMap { language,box in
                box.state == .on ? language.code : nil
            }
            defaults.set(selected,forKey:"preferredLanguages")
        }
    }
    @objc func quit(){NSApp.terminate(nil)}
    @objc func login(){
        do {
            let service=SMAppService.mainApp
            if service.status == .enabled {try service.unregister()} else {try service.register()}
            if service.status == .requiresApproval {SMAppService.openSystemSettingsLoginItems()}
        }catch{_ = present("Login items",error.localizedDescription)}
    }
    @objc func details(){
        let dictation=Usage.load(.dictation), transcribe=Usage.load(.transcribe)
        let lines=[("Today",dictation.today+transcribe.today),("All time",dictation.total+transcribe.total),
                   ("Transcribe today",transcribe.today),("Transcribe all time",transcribe.total)].map{ title,c in
            "\(title)    \(c.line)\nWhisper $\(String(format:"%.5f",c.speech)) · GPT-OSS $\(String(format:"%.5f",c.cleanup))\n\(Int(c.billed))s billed · \(c.input) input (\(c.cached) cached) · \(c.output) output"
        }
        _ = present("Estimated usage in USD",lines.joined(separator:"\n\n")+"\n\nToday and All time include Transcribe, used by other apps such as sttop.")
    }
    @objc func editKey(){
        let field=NSSecureTextField(frame:NSRect(x:0,y:0,width:355,height:26))
        field.placeholderString="Groq API key (gsk_…)"
        while true{
            let result=present("Connect Silabro to Groq","Groq receives audio and text. Charges may apply.\nCreate a key at https://console.groq.com/keys and paste it here to save it in your login keychain.",field)
            guard result == .alertFirstButtonReturn else{return}
            let key=field.stringValue.trimmingCharacters(in:.whitespacesAndNewlines)
            if !key.hasPrefix("gsk_") || key.count<=4 || key.contains(where:{$0.isWhitespace}){
                _ = present("Invalid format","Paste the key starting with gsk_ without spaces.");continue
            }
            do{try Secret.set(key);idle()}catch{_ = present("Keychain",error.localizedDescription)}
            return
        }
    }
    @objc func editPrompt(){ editText(rules:false) }
    @objc func editRules(){ editText(rules:true) }
    func editText(rules:Bool){
        let key = rules ? "outputRules" : "prompt"
        let initial = rules ? "" : original
        let title = rules ? "Output rules" : "Formatting prompt"
        let hint = rules
            ? "Paste a JSON array. Leave blank to disable.\n[\"lowercase\", {\"pattern\":\"[¿?]\", \"replace\":\"\"}]"
            : "Leave blank to use only speech-to-text."
        let box=NSScrollView(frame:NSRect(x:0,y:0,width:415,height:210))
        let text=NSTextView(frame:box.bounds)
        text.isRichText=false
        text.isAutomaticQuoteSubstitutionEnabled=false
        text.font=NSFont.systemFont(ofSize:14)
        text.isAutomaticDashSubstitutionEnabled=false
        text.isAutomaticTextReplacementEnabled=false
        text.string=defaults.string(forKey:key) ?? initial
        box.documentView=text;box.hasVerticalScroller=true
        while true{
            let choice=present(title,hint,box,reset:true)
            if choice == .alertThirdButtonReturn{text.string=initial;continue}
            if choice == .alertFirstButtonReturn{
                let value=text.string.trimmingCharacters(in:.whitespacesAndNewlines)
                if rules {
                    do { _ = try OutputRules(value) }
                    catch { _ = present(title,error.localizedDescription); continue }
                }
                defaults.set(value,forKey:key)
            }
            return
        }
    }
    @objc func choose(){
        let dialog=NSAlert()
        dialog.messageText="Press a shortcut"
        dialog.informativeText="Use a key with optional modifiers. Esc cancels."
        dialog.addButton(withTitle:"Cancel")
        var chosen:NSEvent?
        let monitor=NSEvent.addLocalMonitorForEvents(matching:.keyDown){event in
            if event.keyCode != kVK_Escape{chosen=event}
            NSApp.abortModal()
            return nil
        }
        NSApp.activate(ignoringOtherApps:true)
        dialog.runModal()
        if let monitor=monitor {NSEvent.removeMonitor(monitor)}
        guard let e=chosen else{return}
        let key=UInt32(e.keyCode),flags=modifiers(e.modifierFlags)
        if key==code && flags==mods && hotkey != nil{return}
        guard bind(key,flags) else{_ = present("Shortcut unavailable","Choose another combination.");return}
        let name=e.keyCode==kVK_Space ? "Space" : (e.charactersIgnoringModifiers?.uppercased() ?? "Key \(key)")
        let label=masks.filter{flags & $0.1 != 0}.map{$0.2}.joined()+name
        defaults.set(Int(key),forKey:"code");defaults.set(Int(flags),forKey:"mods");defaults.set(label,forKey:"shortcut")
        idle()
    }

    func symbol(_ name:String,_ color:NSColor?,_ hint:String){
        item.button?.image=NSImage(systemSymbolName:name,accessibilityDescription:hint)
        item.button?.contentTintColor=color
        item.button?.toolTip=hint
    }
    func idle(){symbol("circle",nil,"Silabro · Hold "+shortcut+" to talk")}
    func fail(_ message:String){symbol("exclamationmark.circle",.systemRed,message)}
    func press(){
        if held || pending || recording || NSApp.modalWindow != nil{return}
        held=true
        guard AVCaptureDevice.authorizationStatus(for:.audio) == .authorized else{
            AVCaptureDevice.requestAccess(for:.audio){allowed in
                DispatchQueue.main.async {if !allowed{self.fail("Allow microphone access in System Settings.")}}
            }
            return
        }
        if !AXIsProcessTrusted(){
            let opts=["AXTrustedCheckOptionPrompt":true] as CFDictionary
            _ = AXIsProcessTrustedWithOptions(opts)
            fail("Grant Accessibility access and press the shortcut again.")
            return
        }
        guard let app=NSWorkspace.shared.frontmostApplication,app.processIdentifier != ProcessInfo.processInfo.processIdentifier else{return}
        target=app.processIdentifier
        do{
            guard let groq=try savedGroq(.dictation) else{editKey();return}
            session=groq
            try mic.start()
        }catch{fail(error.localizedDescription);return}
        started=Date();recording=true
        symbol("waveform",.systemGreen,"Recording")
        overlay.show()
        timer=Timer.scheduledTimer(withTimeInterval:0.05,repeats:true){[weak self] _ in self?.tick()}
    }

    func tick(){
        if recording {
            if NSWorkspace.shared.frontmostApplication?.processIdentifier != target{
                _ = mic.stop();recording=false;held=false;finish();return
            }
            if Date().timeIntervalSince(started)>=120 || (modifiers(NSEvent.modifierFlags) & mods) != mods {
                releaseKey()
            }
        }
        overlay.canvas.update(mic.meter(),pending)
    }
    func releaseKey(){
        held=false
        guard recording,let service=session else{return}
        recording=false
        let pcm=mic.stop()
        guard pcm.count>3840 else{finish();return}
        pending=true
        symbol("ellipsis.circle",.systemPurple,"Transcribing")
        overlay.canvas.update(0,true)
        Task { @MainActor in
            do{
                let text=try await service.transcribe(pcm)
                for _ in 0..<40 {
                    if modifiers(NSEvent.modifierFlags)==0 {break}
                    try await Task.sleep(nanoseconds:50_000_000)
                }
                guard modifiers(NSEvent.modifierFlags)==0,NSWorkspace.shared.frontmostApplication?.processIdentifier==target else{
                    finish("Focus changed or a modifier is held. Text discarded.");return
                }
                typeText(text)
                finish()
            }catch{finish(error.localizedDescription)}
        }
    }
    func typeText(_ text:String){
        var buffer=[UniChar]()
        func flush(){
            guard !buffer.isEmpty,NSWorkspace.shared.frontmostApplication?.processIdentifier==target else{return}
            for down in [true,false]{
                let event=CGEvent(keyboardEventSource:nil,virtualKey:0,keyDown:down)
                event?.flags=[]
                event?.keyboardSetUnicodeString(stringLength:buffer.count,unicodeString:buffer)
                event?.postToPid(target)
            }
            buffer.removeAll(keepingCapacity:true)
        }
        for scalar in text.unicodeScalars{
            if buffer.count>=18 {flush()}
            buffer.append(contentsOf:scalar.utf16)
        }
        flush()
    }
    func finish(_ message:String?=nil){
        pending=false;session=nil
        timer?.invalidate();timer=nil
        overlay.panel.orderOut(nil)
        if let message=message{fail(message)}else{idle()}
        if restart {relaunch()}
    }

    @objc func toggleUpdates(){defaults.set(!defaults.bool(forKey:"updatesOff"),forKey:"updatesOff")}
    func checkUpdates(){
        guard !defaults.bool(forKey:"updatesOff"),!pending,!recording else{return}
        updateNow()
    }
    @objc func updateNow(){
        guard !updateRunning,!restart,FileManager.default.isExecutableFile(atPath:updateScript.path) else{return}
        let process=Process()
        process.executableURL=updateScript;process.arguments=["--update"]
        process.terminationHandler={ child in
            DispatchQueue.main.async{
                self.updateRunning=false
                if child.terminationStatus==10{
                    self.updateLabel="Restarting when idle…"
                    self.restart=true
                    if !self.recording && !self.pending{self.relaunch()}
                }else{
                    self.updateLabel=child.terminationStatus==0 ? "Up to date · Check again" : "Update failed · Retry"
                }
            }
        }
        do{
            try process.run()
            updateRunning=true
            updateLabel="Checking for updates…"
        }catch{updateLabel="Update failed · Retry"}
    }
    func relaunch(){
        if NSApp.modalWindow != nil {DispatchQueue.main.asyncAfter(deadline:.now()+3){self.relaunch()};return}
        guard !recording && !pending else{return}
        let open=Process()
        open.executableURL=URL(fileURLWithPath:"/usr/bin/open")
        open.arguments=["-n",Bundle.main.bundlePath]
        do{try open.run();NSApp.terminate(nil)}catch{fail("Restart Silabro to finish updating.")}
    }
}

if CommandLine.arguments.contains("--self-test"){
    precondition(!original.isEmpty && !languages.isEmpty)
    precondition(wav(Data(count:32000)).count==32044)
    var cost=Cost()
    cost.charge(audio:2,usage:[:])
    precondition(cost.billed==10)
    precondition((cost+cost).billed==20)
    let rules = try OutputRules(##"["lowercase",{"pattern":"[¿?]","replace":""},{"pattern":"ticket (\\d+)","replace":"#$1"}]"##)
    precondition((try? rules.apply("¿QUÉ? Ticket 42 y ticket 7")) == "qué #42 y #7")
    precondition((try? rules.apply("¿?")) == "")
    precondition((try? OutputRules(#"[{"pattern":"[","replace":""}]"#)) == nil)
    precondition((try? OutputRules(#"[{"pattern":"x","replace":"\n"}]"#)) == nil)
    print("Silabro self-test passed")
    exit(0)
}
if CommandLine.arguments.contains("--transcribe"){transcribeInput()}
let application=NSApplication.shared
let delegate=Silabro()
application.delegate=delegate
application.setActivationPolicy(.accessory)
application.run()
