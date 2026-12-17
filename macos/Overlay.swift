import AppKit

final class Overlay {
    let panel = NSPanel(contentRect: NSRect(x:0,y:0,width:220,height:44),
                        styleMask:[.borderless,.nonactivatingPanel],backing:.buffered,defer:false)
    let canvas = Meter(frame:NSRect(x:0,y:0,width:220,height:44))
    init() {
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.level = .floating
        panel.ignoresMouseEvents = true
        panel.hidesOnDeactivate = false
        panel.collectionBehavior = [.canJoinAllSpaces,.fullScreenAuxiliary,.ignoresCycle]
        panel.contentView = canvas
        panel.isReleasedWhenClosed = false
    }
    func show() {
        let screen = NSScreen.main ?? NSScreen.screens.first
        guard let rect = screen?.visibleFrame else { return }
        panel.setFrameOrigin(NSPoint(x:rect.midX-110,y:rect.minY+36))
        canvas.history = Array(repeating:0,count:15)
        canvas.processing = false
        canvas.needsDisplay = true
        panel.orderFrontRegardless()
    }
}

final class Meter: NSView {
    var history = [CGFloat](repeating:0,count:15)
    var processing = false
    var phase:CGFloat = 0
    func update(_ level:Float, _ busy:Bool) {
        history.removeFirst()
        history.append(CGFloat(level))
        processing = busy
        phase += 0.26
        needsDisplay = true
    }
    override func draw(_ dirtyRect: NSRect) {
        let frame = NSBezierPath(roundedRect: bounds.insetBy(dx:0.5,dy:0.5), xRadius:22, yRadius:22)
        NSColor(srgbRed:0.115,green:0.11,blue:0.17,alpha:0.98).setFill()
        frame.fill()
        NSColor.white.withAlphaComponent(0.2).setStroke()
        frame.stroke()
        let tint = processing ? NSColor(srgbRed:0.75,green:0.61,blue:1,alpha:1) : NSColor(srgbRed:0.41,green:1,blue:0.74,alpha:1)
        tint.setFill()
        NSBezierPath(ovalIn:NSRect(x:19,y:18,width:8,height:8)).fill()
        let title = processing ? "Transcribing" : "Recording"
        (title as NSString).draw(at:NSPoint(x:38,y:14),withAttributes:[.font:NSFont.systemFont(ofSize:13,weight:.semibold),.foregroundColor:NSColor.white])
        for (i,value) in history.enumerated() {
            let h:CGFloat = processing ? 4+10*abs(sin(CGFloat(i)*0.45-phase)) : 3+20*value
            NSBezierPath(roundedRect:NSRect(x:132+CGFloat(i)*4.6,y:22-h/2,width:2.8,height:h),xRadius:1.4,yRadius:1.4).fill()
        }
    }
}
