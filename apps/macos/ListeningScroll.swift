import AppKit

/// Draw below the document. Rows and collection items remain native,
/// including their focus rings, accessibility, and selection behaviour.
final class ListeningScroll: NSScrollView {
    private let selected = GlassLens()
    private let hovered = GlassLens()
    private let offsetX = GlassSpring()
    private let offsetY = GlassSpring()
    private let contact = GlassSpring()
    // Use one pool of light per list or grid, including on the
    // currently selected item. Keep all real table controls stationary.
    var rowLight: GlassFeedback?
    private let hoverLift = GlassSpring()
    private let hoverSlide = GlassSpring()
    private var last = NSRect.zero
    private var hot = NSRect.zero
    private var tracking: NSTrackingArea?
    private var watching = false
    private var scrollOffset = NSPoint.zero
    private var retarget = false
    private var point: NSPoint?

    func observeDocument() {
        guard !watching else { return }
        watching = true
        contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(self, selector: #selector(scrolled(_:)),
            name: NSView.boundsDidChangeNotification, object: contentView)
    }

    @objc private func scrolled(_ note: Notification) {
        point = nil
        hot = .zero
        rowLight?.stop()
        hoverLift.set(0,in:self,animate:false)
        hoverSlide.set(0,in:self,animate:false)
        retarget = false
        needsDisplay = true
    }
    func markSelection() {
        retarget = true
        needsDisplay = true
    }
    override func viewDidHide() {
        super.viewDidHide()
        selected.clear()
        hovered.clear()
        rowLight?.stop()
        hoverLift.set(0,in:self,animate:false)
        hoverSlide.set(0,in:self,animate:false)
        last = .zero
        hot = .zero
        point = nil
        contact.set(0,in:self,animate:false)
        retarget = false
    }
    override func viewDidUnhide() {
        super.viewDidUnhide()
        needsDisplay = true
    }
    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        if let tracking { removeTrackingArea(tracking) }
        let area = NSTrackingArea(rect:.zero,options:[.inVisibleRect,.activeInKeyWindow,.mouseEnteredAndExited,.mouseMoved],
                                  owner:self,userInfo:nil)
        addTrackingArea(area)
        tracking = area
    }
    override func mouseEntered(with event: NSEvent) { mouseMoved(with:event) }
    override func mouseMoved(with event: NSEvent) {
        guard Glass.clear else { return }
        let here = convert(event.locationInWindow,from:nil)
        point = here
        rowLight?.track(self,event:event)
        if hot.isEmpty || !hot.contains(here) { needsDisplay = true }
    }
    override func mouseExited(with event: NSEvent) {
        rowLight?.track(self,event:nil)
        point = nil
        needsDisplay = true
    }

    // Use the actual item frame. A wrapped grid is not a fixed number of
    // columns, and the last line may not fill the width of the viewport.
    private func rect(at location: NSPoint? = nil) -> NSRect {
        guard let document = documentView else { return .zero }
        let raw: NSRect
        if let table = document as? NSTableView {
            let index = location.map { table.row(at:table.convert($0,from:self)) } ?? table.selectedRow
            guard index >= 0, index < table.numberOfRows else { return .zero }
            raw = table.rect(ofRow:index)
        } else if let grid = document as? NSCollectionView {
            let path: IndexPath?
            if let location { path = grid.indexPathForItem(at:grid.convert(location,from:self)) }
            else { path = grid.selectionIndexPaths.first }
            guard let path, path.section == 0, grid.numberOfSections > 0,
                  path.item < grid.numberOfItems(inSection:0),
                  let frame = grid.collectionViewLayout?.layoutAttributesForItem(at:path)?.frame else { return .zero }
            raw = frame
        } else { return .zero }
        let local = document.convert(raw,to:self)
        return local.intersects(contentView.frame) ? local:.zero
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        guard Glass.clear, !isHiddenOrHasHiddenAncestor, !contentView.frame.isEmpty,
              let ctx = NSGraphicsContext.current?.cgContext else {
            last = .zero
            hot = .zero
            selected.clear()
            hovered.clear()
            return
        }
        let destination = rect()
        let moved = contentView.bounds.origin != scrollOffset
        if moved || destination != last {
            let shift = NSPoint(x:last.midX-destination.midX + offsetX.value,
                                y:last.midY-destination.midY + offsetY.value)
            let glide = retarget && !moved && !last.isEmpty && last.size == destination.size &&
                abs(shift.y) <= destination.height * 2.3 && abs(shift.x) <= destination.width * 2.3
            offsetX.set(glide ? shift.x:0,in:self,animate:false)
            offsetY.set(glide ? shift.y:0,in:self,animate:false)
            if glide {
                offsetX.set(0,in:self,curve:AUD_SPRING_NAV)
                offsetY.set(0,in:self,curve:AUD_SPRING_NAV)
            }
            last = destination
            scrollOffset = contentView.bounds.origin
        }
        retarget = false
        ctx.saveGState()
        defer { ctx.restoreGState() }
        ctx.clip(to:contentView.frame)
        let grid = documentView is NSCollectionView
        let radius: CGFloat = grid ? 16 : 15
        let underMouse = point.map { rect(at:$0) } ?? .zero
        let light = !underMouse.isEmpty && underMouse != destination && window?.isKeyWindow == true
        if light && hot != underMouse {
            let dy = hot.minY - underMouse.minY
            let dx = hot.minX - underMouse.minX
            if rowLight != nil && !moved && contact.value > 0.01 && hot.size == underMouse.size &&
                abs(dy+hoverLift.value) < 2.3*hot.height && abs(dx+hoverSlide.value) < 2.3*hot.width {
                hoverLift.rebase(by:dy)
                hoverSlide.rebase(by:dx)
                hoverLift.set(0,in:self,curve:AUD_SPRING_NAV)
                hoverSlide.set(0,in:self,curve:AUD_SPRING_NAV)
            } else {
                hoverLift.set(0,in:self,animate:false)
                hoverSlide.set(0,in:self,animate:false)
            }
            hot = underMouse
        }
        contact.set(light ? 1:0,in:self,animate:!moved,curve:light ? AUD_SPRING_LIGHT:AUD_SPRING_LEAVE)
        if !hot.isEmpty && contact.value > 0.01 {
            ctx.saveGState()
            ctx.setAlpha(min(1,contact.value))
            ctx.translateBy(x:hoverSlide.value,y:hoverLift.value)
            hovered.draw(self,rect:hot,as:.hoveredItem,radius:radius,inset:2)
            ctx.restoreGState()
        }
        defer {
            if let rowLight, !underMouse.isEmpty, window?.isKeyWindow == true {
                let row = underMouse == destination ?
                    destination.offsetBy(dx:offsetX.value,dy:offsetY.value):hot.offsetBy(dx:hoverSlide.value,dy:hoverLift.value)
                let path = NSBezierPath(roundedRect:row.insetBy(dx:2,dy:2),xRadius:radius,yRadius:radius)
                rowLight.shine(path,radius:radius,dark:Glass.dark(self))
            }
        }
        guard !destination.isEmpty else { return }
        let x = min(5, abs(offsetX.velocity)*0.002)
        let y = min(4, abs(offsetY.velocity)*0.002)
        let item = destination.offsetBy(dx:offsetX.value,dy:offsetY.value).insetBy(dx:-x,dy:-y)
        if !selected.draw(self,rect:item,as:.selectedItem,radius:radius,inset:2) {
            Palette.soft.setFill()
            NSBezierPath(roundedRect:item.insetBy(dx:2,dy:2),xRadius:radius,yRadius:radius).fill()
        }
    }
}

extension ListeningScroll {
    private func rowFrame(_ row: Int) -> NSRect? {
        if let table = documentView as? NSTableView, row < table.numberOfRows {
            return table.rect(ofRow:row)
        }
        if let grid = documentView as? NSCollectionView, grid.numberOfSections > 0,
           row < grid.numberOfItems(inSection:0) {
            return grid.collectionViewLayout?.layoutAttributesForItem(at:IndexPath(item:row,section:0))?.frame
        }
        return nil
    }

    func containsRow(_ row: Int) -> Bool {
        guard let frame = rowFrame(row) else { return false }
        return frame.intersects(documentVisibleRect)
    }

    /// Retain only the first visible ID and the fraction clipped above it.
    /// Retaining a raw scroll offset fails when the number of columns changes.
    func anchor(in books: [Book]) -> SearchOrigin.Anchor? {
        let area = documentVisibleRect
        guard !area.isEmpty else { return nil }
        for row in books.indices {
            guard let rect = rowFrame(row), rect.height > 0, rect.intersects(area) else { continue }
            return .init(item:books[row].id, fraction:min(1,max(0,(area.minY-rect.minY)/rect.height)))
        }
        return nil
    }

    func restore(_ spot: SearchOrigin.Anchor, in books: [Book]) {
        guard let doc = documentView, let row = books.firstIndex(where:{ $0.id == spot.item }),
              let rect = rowFrame(row), !rect.isEmpty else { return }
        let top = rect.minY + rect.height*spot.fraction
        let end = max(0,doc.bounds.height-contentView.bounds.height)
        contentView.scroll(to:NSPoint(x:0,y:min(end,row == 0 && spot.fraction == 0 ? 0 : max(0,top))))
        reflectScrolledClipView(contentView)
        markSelection()
    }
}
