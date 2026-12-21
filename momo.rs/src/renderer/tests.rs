use image::{ImageFormat, Rgba, RgbaImage};
use wgpu::TextureFormat;

use super::{Brush, HEIGHT, Quad, View, WIDTH, export};
use crate::document::{Command, History, Stroke, Tool, format};

const PAPER: Rgba<u8> = Rgba([255, 240, 188, 255]);
const BLUE: Rgba<u8> = Rgba([48, 70, 206, 255]);
const TRIM: Rgba<u8> = Rgba([80, 52, 59, 255]);
const EXPORT: View = View::export(0xff_f0_bc);

fn gpu() -> (wgpu::Device, wgpu::Queue) {
    let instance = wgpu::Instance::default();
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .unwrap();
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap()
}

fn decode(readback: impl Future<Output = anyhow::Result<RgbaImage>>) -> RgbaImage {
    let snapshot = pollster::block_on(readback).unwrap();
    let png = export::encode_png(&snapshot).unwrap();
    let pixels = image::load_from_memory_with_format(&png, ImageFormat::Png)
        .unwrap()
        .into_rgba8();
    assert_eq!(pixels.dimensions(), (1248, 1008));
    assert!(
        snapshot == pixels,
        "save preview must match the exported PNG"
    );
    pixels
}

#[test]
fn incremental_ink_clear_undo_and_replay_match_the_export() {
    let (device, queue) = gpu();
    let format = TextureFormat::Bgra8Unorm;
    let mut brush = Brush::new(&device);
    let quad = Quad::new(&device, &brush.canvas, format);
    let mut border = RgbaImage::new(WIDTH.into(), HEIGHT.into());
    border[(200, 301)] = Rgba([199, 18, 40, 128]);
    border[(304, 301)] = TRIM;
    border[(139, 1007)] = Rgba([47, 189, 35, 96]);
    quad.set_border(&queue, &border).unwrap();
    let draw =
        |brush: &mut Brush, view| export::render(&device, &queue, brush, &quad, format, view);

    let blue = Tool::Pen(0x30_46_ce);
    let red = Tool::Pen(0xe8_40_20);
    let dot = [150.5, 240.5];
    let start = [98.5, 301.5];
    let end = [466.5, 301.5];
    let cross = [310.5, 301.5];
    let corner = [82.5, 82.5];
    brush.segment(dot, dot, blue, 8.);
    brush.segment(corner, corner, blue, 40.);
    brush.segment(start, start, blue, 40.);
    let first = draw(&mut brush, EXPORT);
    assert!(!brush.is_dirty());
    brush.segment(start, end, blue, 40.);
    brush.segment(cross, cross, Tool::Eraser, 18.);
    brush.segment(cross, cross, red, 8.);
    let live = decode(draw(&mut brush, EXPORT));
    // The first snapshot is still independent when collected after later edits.
    assert_eq!(decode(first)[(310, 301)], PAPER);
    assert_eq!(live[(153, 240)], BLUE);
    assert_eq!(live[(155, 240)], PAPER);
    assert_eq!(live[(200, 301)], Rgba([124, 44, 123, 255]));
    assert_eq!(live[(200, 320)], BLUE);
    assert_eq!(live[(200, 322)], PAPER);
    assert_eq!(live[(310, 301)], Rgba([232, 64, 32, 255]));
    assert_eq!(live[(318, 301)], PAPER);
    assert_eq!(live[(320, 301)], BLUE);
    assert_eq!(live[(304, 301)], TRIM);
    assert_eq!(live[(76, 76)], Rgba([0; 4]));
    assert_eq!(live[(76, 90)], BLUE);
    assert_eq!(live[(75, 90)], Rgba([0; 4]));
    assert_eq!(live[(139, 1007)], border[(139, 1007)]);

    let strokes = [
        Stroke {
            tool: blue,
            diameter: 8.,
            points: vec![dot],
        },
        Stroke {
            tool: blue,
            diameter: 40.,
            points: vec![corner],
        },
        Stroke {
            tool: blue,
            diameter: 40.,
            points: vec![start, end],
        },
        Stroke {
            tool: Tool::Eraser,
            diameter: 18.,
            points: vec![cross],
        },
        Stroke {
            tool: red,
            diameter: 8.,
            points: vec![cross],
        },
    ];
    brush.segment(dot, cross, red, 40.);
    brush.clear();
    let cleared = decode(draw(&mut brush, EXPORT));
    assert_eq!(cleared[(150, 240)], PAPER);
    assert_eq!(cleared[(310, 301)], PAPER);
    assert_eq!(cleared[(304, 301)], TRIM);
    brush.replay(&strokes[..4]);
    let undone = decode(draw(&mut brush, View::export(0x12_45_52)));
    assert_eq!(undone[(310, 301)], Rgba([18, 69, 82, 255]));
    assert_eq!(undone[(304, 301)], TRIM);
    brush.replay(&strokes);
    assert!(decode(draw(&mut brush, EXPORT)) == live);
}

#[test]
fn smoothed_ink_and_erasure_survive_save_and_replay() {
    let (device, queue) = gpu();
    let format = TextureFormat::Rgba8Unorm;
    let mut brush = Brush::new(&device);
    let quad = Quad::new(&device, &brush.canvas, format);
    let draw = |brush: &mut Brush| {
        decode(export::render(
            &device, &queue, brush, &quad, format, EXPORT,
        ))
    };
    let mut history = History::default();
    let blue = Tool::Pen(0x30_46_ce);
    let start = [220.5, 420.5];
    let moves = [[220.5, 260.5], [380.5, 260.5], [380.5, 420.5]];
    let mut pen = brush.start(start, blue, 18.);
    for to in moves {
        brush.extend(&mut pen, to);
    }
    // The middle span bows 20 pixels above the chord before release.
    let drawing = draw(&mut brush);
    assert_eq!(drawing[(300, 240)], BLUE);
    assert_eq!(drawing[(300, 260)], PAPER);
    history.execute(Command::Stroke(brush.finish(pen)));

    let mut eraser = brush.start(start, Tool::Eraser, 8.);
    for to in moves {
        brush.extend(&mut eraser, to);
    }
    history.execute(Command::Stroke(brush.finish(eraser)));
    // The curve goes past the bottom of the stamp between two valid inputs.
    let mut edge = brush.start([800., 900.], blue, 8.);
    for to in [[800., 1007.], [960., 1007.], [960., 900.]] {
        brush.extend(&mut edge, to);
    }
    history.execute(Command::Stroke(brush.finish(edge)));
    let live = draw(&mut brush);
    assert_eq!(live[(300, 240)], PAPER);
    assert_eq!(live[(300, 246)], BLUE);
    assert_eq!(live[(380, 420)], PAPER);
    assert_eq!(live[(380, 426)], BLUE);

    // Leave diagonally, move down the desk, then re-enter horizontally.
    let mut excursion = brush.start([820.5, 550.5], blue, 18.);
    for to in [
        [1620.5, 150.5],
        [1800.5, 60.5],
        [1800.5, 800.5],
        [1340.5, 800.5],
        [820.5, 800.5],
    ] {
        brush.extend(&mut excursion, to);
    }
    history.execute(Command::Stroke(brush.finish(excursion)));
    let returned = draw(&mut brush);
    assert_eq!(returned[(1160, 380)], BLUE);
    assert_eq!(returned[(1160, 590)], PAPER);
    assert_eq!(returned[(1160, 800)], BLUE);
    assert_eq!(returned[(1172, 800)], Rgba([0; 4]));
    assert!(history.undo());
    brush.replay(history.document().strokes());
    assert!(draw(&mut brush) == live);
    assert!(history.redo());

    let bytes = format::encode(history.document()).unwrap();
    let reopened = format::decode(&bytes).unwrap();
    brush.replay(reopened.strokes());
    assert!(draw(&mut brush) == returned);

    let commands: Vec<_> = reopened
        .strokes()
        .iter()
        .cloned()
        .map(Command::Stroke)
        .collect();
    let stream = crate::document::stream::encode(&commands.into()).unwrap();
    let mut replayed = History::default();
    replayed
        .execute_batch(crate::document::stream::decode(&stream).unwrap())
        .unwrap();
    brush.replay(replayed.document().strokes());
    assert!(draw(&mut brush) == returned);
}

#[test]
fn border_switch_and_navigation_only_change_presentation() {
    let (device, queue) = gpu();
    let format = TextureFormat::Rgba8Unorm;
    let mut brush = Brush::new(&device);
    let quad = Quad::new(&device, &brush.canvas, format);
    let draw = |brush: &mut Brush, view| {
        decode(export::render(&device, &queue, brush, &quad, format, view))
    };
    let display = View {
        scale: 1.,
        desk_origin: [5.5, 8.5],
        ..EXPORT
    };
    let mut border = RgbaImage::new(WIDTH.into(), HEIGHT.into());
    for x in 120..140 {
        border[(x, 50)] = TRIM;
    }
    border[(130, 50)] = Rgba([0; 4]);
    quad.set_border(&queue, &border).unwrap();
    let dot = [221.5, 318.5];
    brush.segment(dot, dot, Tool::Pen(0x30_46_ce), 18.);
    let pixels = draw(&mut brush, display);
    let desk = Rgba([226, 235, 255, 255]);
    let grid = Rgba([189, 204, 236, 255]);
    let shadow = Rgba([199, 203, 226, 255]);
    assert_eq!(pixels[(0, 0)], desk);
    assert_eq!(pixels[(5, 8)], grid);
    assert_eq!(pixels[(26, 8)], grid);
    assert_eq!(pixels[(124, 50)], TRIM);
    assert_eq!(pixels[(124, 56)], shadow);
    assert_eq!(pixels[(221, 318)], BLUE);

    border[(124, 50)] = Rgba([235, 143, 70, 255]);
    quad.set_border(&queue, &border).unwrap();
    assert!(quad.set_border(&queue, &[0; 3]).is_err());
    assert!(!brush.is_dirty());
    let changed = draw(&mut brush, display);
    assert_eq!(changed[(124, 50)], border[(124, 50)]);
    assert_eq!(changed[(221, 318)], BLUE);
    let retina = draw(
        &mut brush,
        View {
            scale: 2.,
            ..display
        },
    );
    assert_eq!(retina[(53, 17)], grid);
    assert_eq!(retina[(124, 62)], shadow);

    let before = draw(&mut brush, EXPORT);
    assert_eq!(before[(0, 0)], Rgba([0; 4]));
    assert_eq!(before[(129, 50)], TRIM);
    assert_eq!(before[(130, 50)], Rgba([0; 4]));
    assert_eq!(before[(131, 50)], TRIM);
    assert_eq!(before[(124, 56)], Rgba([0; 4]));
    assert!(
        before
            .enumerate_pixels()
            .all(|(x, y, p)| p[3] == 0 || *p == changed[(x, y)])
    );
    let zoomed = draw(
        &mut brush,
        View {
            rect: [0.125, -0.25, 2., 2.],
            ..display
        },
    );
    assert_eq!(zoomed[(599, 385)], BLUE);
    assert_ne!(zoomed[(221, 318)], BLUE);
    assert_eq!(zoomed[(5, 8)], grid);
    assert!(!brush.is_dirty());
    assert!(draw(&mut brush, EXPORT) == before);
    assert!(draw(&mut brush, display) == changed);
}
