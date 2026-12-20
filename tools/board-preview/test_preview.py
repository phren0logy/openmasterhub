"""Offline browser smoke tests. Run after exporting the preview on Linux."""
import os
from pathlib import Path
import shutil
from playwright.sync_api import sync_playwright

file = Path(__file__).resolve().parents[2] / "target/board-preview.html"
assert file.is_file()
with sync_playwright() as driver:
    browser = driver.chromium.launch(executable_path=os.getenv("CHROMIUM") or shutil.which("chromium"))
    page = browser.new_page()
    issues = []
    page.on("pageerror", lambda error: issues.append(str(error)))
    page.on("request", lambda request: issues.append(request.url[:30])
            if request.url.startswith(("http:", "https:")) else None)
    page.goto(file.as_uri())
    page.set_default_timeout(3000)
    page.context.set_offline(True)
    for size in [320, 390, 728, 1200]:
        page.set_viewport_size({"width": size, "height": 900})
        assert page.evaluate("document.documentElement.scrollWidth <= innerWidth")
        assert page.locator("#pad button").count() == 15
        assert page.evaluate("keys.every(k => k.offsetWidth >= 40)")
    # Decode every image and walk every edge, including transitions that
    # depend on which individual threads have already been acknowledged.
    result = page.evaluate("""async () => {
        for (let i=0; i<data.frames.length; i++) {
            const img = new Image(); img.src = url(i); await img.decode();
            if (![72,240].includes(img.width) || img.width !== img.height) throw Error('frame '+i);
        }
        const seen = new Set([0]);
        for (const i of seen) {
            const [pictures, edges] = data.states[i];
            if (pictures.length!==16 || edges.length!==20 ||
                pictures.some(n=>!data.frames[n])) throw Error('state '+i);
            for (const edge of edges) seen.add(Array.isArray(edge)?edge[0]:edge);
        }
        if (seen.size!==data.states.length) throw Error('unreachable state');
        return [seen.size, seen.size * 20, data.frames.length];
    }""")
    print("States, transitions, decoded frames", result)
    keys = page.locator("#pad button")
    def key(i):
        keys.nth(i).click()
    def text(selector):
        return page.locator(selector).inner_text()
    def reset():
        page.click("#reset")
    page.click("#zoom")
    key(2)
    assert "PRs" in text("#name") and "Radar" in text("#mode")
    page.click("#zoom")
    page.click("#flip")
    assert page.locator("#dial").bounding_box()["x"] < keys.first.bounding_box()["x"]
    reset()
    key(2)
    assert "PRs" in text("#mode") or "Pulls" in text("#mode")
    key(5)
    assert "Would open" in text("#description")
    reset()
    key(3)
    assert "Catch up" in text("#mode")
    first = text("#name")
    page.keyboard.press("ArrowRight")
    assert text("#name") != first
    page.click("#dial")
    assert "Would open" in text("#description")
    reset()
    key(4)
    key(5)
    assert "Up" in keys.nth(12).get_attribute("aria-label")
    key(12)
    assert "All" in keys.nth(12).get_attribute("aria-label")
    key(0)
    assert "Desktop" in text("#mode")
    key(14)
    assert "Radar" in text("#mode")
    page.click('[data-k="19"]')
    assert "All projects" not in text("#name")
    reset()
    key(14)
    assert "2/2" in keys.nth(14).get_attribute("aria-label")
    page.click("#ask")
    page.click("#sleep")
    key(0)
    assert text("#mode") == "Agent question"
    key(0)
    assert text("#description") == "Simulated answer · Run tests"
    page.click("#ask")
    page.click("#dial")
    assert "dismissed" in text("#description")
    page.click("summary")
    page.locator(".knob").first.click()
    assert text(".knob:first-child") == "Mute"
    page.locator("input").first.fill("15")
    assert page.locator("output").first.inner_text() == "15"
    reset()
    assert text(".knob:first-child") == "62%"
    assert not issues, issues
    browser.close()
