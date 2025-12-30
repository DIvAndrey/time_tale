use argh::FromArgs;
use image::imageops::{crop_imm, resize, rotate90, FilterType};
use image::{EncodableLayout, Rgba, RgbaImage};
use macroquad::color_u8;
use macroquad::input::{is_key_down, is_key_pressed, KeyCode};
use macroquad::prelude::{
    draw_texture_ex, get_fps, get_frame_time, is_mouse_button_released, mouse_position, next_frame, screen_height,
    vec2, Color, DrawTextureParams, MouseButton, Texture2D, WHITE,
};
use macroquad::shapes::draw_rectangle;
use macroquad::time::get_time;
use macroquad::window::screen_width;
use rfd::FileDialog;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{Read, Write};
use std::mem::swap;

const X_IMAGES_CNT: usize = 5;
const Y_IMAGES_CNT: usize = 3;
const WIDTH: u32 = 4961 / 2;
const HEIGHT: u32 = 3508 / 2;
const CELL_WIDTH: f32 = WIDTH as f32 / X_IMAGES_CNT as f32;
const CELL_HEIGHT: f32 = HEIGHT as f32 / Y_IMAGES_CNT as f32;
const IMAGE_FILE_EXTENSIONS: [&str; 20] = [
    "png", "jpg", "jpeg", "gif", "tif", "tiff", "tga", "dds", "bmp", "ico", "hdr", "exr", "pbm", "pam", "ppm",
    "pgm", "ff", "farbfeld", "qoi", "webp",
];

#[derive(Clone, Copy, Default)]
struct Rect {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

#[derive(Serialize, Deserialize, Clone)]
struct ImageData {
    image_path: String,
    #[serde(skip_serializing, skip_deserializing)]
    image: RgbaImage,
    #[serde(skip_serializing, skip_deserializing)]
    resized_image: RgbaImage,
    scale_coeff: f32,
    offset_coeff_x: f32,
    offset_coeff_y: f32,
    rotations_90: u8,
}

impl ImageData {
    pub fn update_resized_image(&mut self, new_width: u32, new_height: u32, filter_type: FilterType) {
        if new_width != self.resized_image.width()
            || new_height != self.resized_image.height()
            || filter_type == FilterType::Lanczos3
        {
            println!("Resized using {filter_type:?} filter");
            self.resized_image = resize(&self.image, new_width, new_height, filter_type);
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ImageCell {
    pub i1: usize,
    pub i2: usize,
    pub j1: usize,
    pub j2: usize,
    pub image_data: Option<ImageData>,
}

fn get_image_rect(cell: &ImageCell) -> Rect {
    let &ImageCell {
        i1,
        i2,
        j1,
        j2,
        ref image_data,
    } = cell;
    let Some(image_data) = image_data else {
        return Rect {
            x: 0,
            y: 0,
            width: 0,
            height: 0,
        };
    };

    let img_width = CELL_WIDTH * (i2 - i1) as f32 * image_data.scale_coeff;
    let img_height = image_data.image.height() as f32 / image_data.image.width() as f32 * img_width;
    let cell_mid_x = (i1 + i2) as f32 * 0.5 * CELL_WIDTH + image_data.offset_coeff_x * CELL_WIDTH;
    let cell_mid_y = (j1 + j2) as f32 * 0.5 * CELL_HEIGHT + image_data.offset_coeff_y * CELL_HEIGHT;

    Rect {
        x: (cell_mid_x - img_width * 0.5) as i32,
        y: (cell_mid_y - img_height * 0.5) as i32,
        width: img_width as i32,
        height: img_height as i32,
    }
}

fn get_cell_rect(cell: &ImageCell) -> Rect {
    Rect {
        x: (CELL_WIDTH * cell.i1 as f32) as i32,
        y: (CELL_HEIGHT * cell.j1 as f32) as i32,
        width: (CELL_WIDTH * (cell.i2 - cell.i1) as f32) as i32,
        height: (CELL_HEIGHT * (cell.j2 - cell.j1) as f32) as i32,
    }
}

fn intersection(rect1: Rect, rect2: Rect) -> Rect {
    let x1 = rect1.x.max(rect2.x);
    let y1 = rect1.y.max(rect2.y);
    let x2 = (rect1.x + rect1.width).min(rect2.x + rect2.width);
    let y2 = (rect1.y + rect1.height).min(rect2.y + rect2.height);
    Rect {
        x: x1,
        y: y1,
        width: (x2 - x1).max(0),
        height: (y2 - y1).max(0),
    }
}

fn get_visible_rect(cell_rect: Rect, image_rect: Rect) -> Rect {
    let visible = intersection(cell_rect, image_rect);
    Rect {
        x: visible.x - image_rect.x,
        y: visible.y - image_rect.y,
        width: visible.width,
        height: visible.height,
    }
}

fn contains(rect: Rect, x: i32, y: i32) -> bool {
    (rect.x..(rect.x + rect.width)).contains(&x) && (rect.y..(rect.y + rect.height)).contains(&y)
}

fn are_adjacent(cell1: &ImageCell, cell2: &ImageCell) -> bool {
    (cell1.i1 == cell2.i2 || cell1.i2 == cell2.i1) && cell1.j1 == cell2.j1
        || (cell1.j1 == cell2.j2 || cell1.j2 == cell2.j1) && cell1.i1 == cell2.i1
}

fn get_pointed_cell_i(state: &mut ProgramState) -> Option<usize> {
    let (x, y) = mouse_position();
    let x = (x * HEIGHT as f32 / screen_height()) as i32;
    let y = (y * HEIGHT as f32 / screen_height()) as i32;
    let Some((cell2_i, _)) = state
        .image_cells
        .iter()
        .enumerate()
        .filter(|&(_, cell)| contains(get_cell_rect(cell), x, y))
        .next()
    else {
        return None;
    };
    Some(cell2_i)
}

fn merge_cells(state: &mut ProgramState) {
    let Some(mut selected_cell_i) = state.selected_cell_i else {
        return;
    };
    state.selected_cell_i = None;
    let Some(mut cell2_i) = get_pointed_cell_i(state) else {
        return;
    };
    if !are_adjacent(&state.image_cells[selected_cell_i], &state.image_cells[cell2_i]) {
        return;
    }
    if cell2_i < selected_cell_i {
        swap(&mut cell2_i, &mut selected_cell_i);
    }
    let cell2 = state.image_cells.remove(cell2_i);
    let cell1 = state.image_cells.remove(selected_cell_i);
    let new_cell = ImageCell {
        i1: cell1.i1.min(cell2.i1),
        i2: cell1.i2.max(cell2.i2),
        j1: cell1.j1.min(cell2.j1),
        j2: cell1.j2.max(cell2.j2),
        image_data: cell1.image_data.or(cell2.image_data),
    };
    state.image_cells.push(new_cell);
}

fn split_cell(state: &mut ProgramState) {
    let Some(selected_cell_i) = state.selected_cell_i else {
        return;
    };
    state.selected_cell_i = None;
    let cell = state.image_cells.remove(selected_cell_i);
    for i in cell.i1..cell.i2 {
        for j in cell.j1..cell.j2 {
            state.image_cells.push(ImageCell {
                i1: i,
                j1: j,
                i2: i + 1,
                j2: j + 1,
                image_data: cell.image_data.as_ref().map(|data| data.clone()),
            });
        }
    }
}

fn swap_cells(state: &mut ProgramState) {
    let Some(mut cell1_i) = state.selected_cell_i else {
        return;
    };
    let Some(mut cell2_i) = get_pointed_cell_i(state) else {
        return;
    };
    if cell1_i == cell2_i {
        return;
    }
    if cell1_i > cell2_i {
        swap(&mut cell1_i, &mut cell2_i);
    }
    state.selected_cell_i = None;
    let (slice1, slice2) = state.image_cells.split_at_mut(cell2_i);
    swap(&mut slice1[cell1_i].image_data, &mut slice2[0].image_data);
}

fn try_process_image_transformation(state: &mut ProgramState) -> bool {
    let selection = state.selected_cell_i.unwrap();
    let Some(data) = &mut state.image_cells[selection].image_data else {
        return false;
    };
    if is_key_pressed(KeyCode::Left) {
        data.offset_coeff_x -= 0.05;
    } else if is_key_pressed(KeyCode::Right) {
        data.offset_coeff_x += 0.05;
    } else if is_key_pressed(KeyCode::Up) {
        data.offset_coeff_y -= 0.05;
    } else if is_key_pressed(KeyCode::Down) {
        data.offset_coeff_y += 0.05;
    } else if is_key_pressed(KeyCode::F) {
        data.offset_coeff_x -= 0.01;
    } else if is_key_pressed(KeyCode::H) {
        data.offset_coeff_x += 0.01;
    } else if is_key_pressed(KeyCode::T) {
        data.offset_coeff_y -= 0.01;
    } else if is_key_pressed(KeyCode::G) {
        data.offset_coeff_y += 0.01;
    } else if is_key_pressed(KeyCode::I) {
        data.scale_coeff *= 1.1_f32.sqrt();
    } else if is_key_pressed(KeyCode::K) {
        data.scale_coeff /= 1.1_f32.sqrt();
        data.scale_coeff = data.scale_coeff.max(0.1);
    } else if is_key_pressed(KeyCode::U) {
        data.scale_coeff *= 1.05_f32.sqrt();
    } else if is_key_pressed(KeyCode::J) {
        data.scale_coeff /= 1.05_f32.sqrt();
        data.scale_coeff = data.scale_coeff.max(0.1);
    } else if is_key_pressed(KeyCode::R) {
        data.rotations_90 = (data.rotations_90 + 1) % 4;
        data.image = rotate90(&data.image);
        data.resized_image = data.image.clone();
    } else {
        return false;
    }
    true
}

fn load_image_cells(args: &CliArgs) -> Vec<ImageCell> {
    let project_path = FileDialog::new()
        .add_filter("postcard", &["postcard"])
        .set_directory(&args.save_path)
        .pick_file();
    if let Some(path) = &project_path {
        let mut buf = vec![];
        File::open(path).unwrap().read_to_end(&mut buf).unwrap();
        let mut image_cells: Vec<ImageCell> = postcard::from_bytes(&buf).unwrap();
        for cell in &mut image_cells {
            if let Some(data) = &mut cell.image_data {
                data.image = image::open(&data.image_path).unwrap().to_rgba8();
                for _ in 0..data.rotations_90 {
                    data.image = rotate90(&data.image);
                }
                data.resized_image = data.image.clone();
            }
        }
        image_cells
    } else {
        let mut image_cells = Vec::with_capacity(X_IMAGES_CNT * Y_IMAGES_CNT);
        for i in 0..X_IMAGES_CNT {
            for j in 0..Y_IMAGES_CNT {
                image_cells.push(ImageCell {
                    i1: i,
                    i2: i + 1,
                    j1: j,
                    j2: j + 1,
                    image_data: None,
                });
            }
        }
        image_cells
    }
}

fn update_main_image(state: &mut ProgramState, filter_type: FilterType) {
    if filter_type == FilterType::Lanczos3 {
        state.main_image = state.filled_white_image.clone();
    } else {
        state.main_image = state.chess_pattern_image.clone();
    }
    for (cell_i, cell) in state.image_cells.iter_mut().enumerate() {
        let cell_rect = get_cell_rect(cell);
        let image_rect = get_image_rect(cell);
        let Some(image_data) = &mut cell.image_data else {
            continue;
        };

        // Updating the resized image if required
        image_data.update_resized_image(image_rect.width as u32, image_rect.height as u32, filter_type);

        let visible_rect = get_visible_rect(cell_rect, image_rect);
        let mut image_part = crop_imm(
            &image_data.resized_image,
            visible_rect.x.max(0) as u32,
            visible_rect.y.max(0) as u32,
            visible_rect.width.max(0) as u32,
            visible_rect.height.max(0) as u32,
        )
        .to_image();
        if state.selected_cell_i == Some(cell_i) && filter_type != FilterType::Lanczos3 {
            image_part = image::imageops::brighten(&image_part, 10);
        }
        let x1 = image_rect.x.max(cell_rect.x);
        let y1 = image_rect.y.max(cell_rect.y);

        image::imageops::replace(&mut state.main_image, &image_part, x1 as i64, y1 as i64);
    }
}

fn is_menu_closed(state: &mut ProgramState) -> bool {
    get_time() - state.menu_closing_time > get_frame_time() as f64 + 0.2
}

fn is_image_selected(state: &mut ProgramState) -> bool {
    state.selected_cell_i.is_some() && is_menu_closed(state)
}

fn activate_save_menu(state: &mut ProgramState) {
    if let Some(path) = FileDialog::new()
        .set_directory(&state.cli_args.save_path)
        .add_filter("image", &IMAGE_FILE_EXTENSIONS)
        .save_file()
    {
        update_main_image(state, FilterType::Lanczos3);
        state.main_image.save(&path).unwrap();
        let postcard_path = path.with_extension("postcard");
        let serialized = postcard::to_allocvec(&state.image_cells).unwrap();
        File::create(postcard_path).unwrap().write_all(&serialized).unwrap();
    }
    state.menu_closing_time = get_time();
}

fn activate_image_selection_menu(state: &mut ProgramState) {
    let (x, y) = mouse_position();
    let x = (x * HEIGHT as f32 / screen_height()) as i32;
    let y = (y * HEIGHT as f32 / screen_height()) as i32;
    for cell in &mut state.image_cells {
        let cell_rect = get_cell_rect(cell);
        if !contains(cell_rect, x, y) {
            continue;
        }
        let image_path = FileDialog::new()
            .add_filter("image", &IMAGE_FILE_EXTENSIONS)
            .set_directory(&state.cli_args.images_path)
            .pick_file();
        if let Some(path) = &image_path {
            let image = image::open(path).unwrap().to_rgba8();
            cell.image_data = Some(ImageData {
                image_path: path.to_str().unwrap().to_string(),
                resized_image: image.clone(),
                image,
                scale_coeff: 1.0,
                offset_coeff_x: 0.0,
                offset_coeff_y: 0.0,
                rotations_90: 0,
            });
        }
        state.menu_closing_time = get_time();
    }
}

fn select_image(state: &mut ProgramState) {
    let (x, y) = mouse_position();
    let x = (x * HEIGHT as f32 / screen_height()) as i32;
    let y = (y * HEIGHT as f32 / screen_height()) as i32;
    for (cell_i, cell) in state.image_cells.iter().enumerate() {
        let cell_rect = get_cell_rect(cell);
        if !contains(cell_rect, x, y) {
            continue;
        }
        if state.selected_cell_i == Some(cell_i) {
            state.selected_cell_i = None;
        } else {
            state.selected_cell_i = Some(cell_i);
        }
    }
}

fn process_action(state: &mut ProgramState) {
    if is_key_down(KeyCode::LeftControl) && is_key_pressed(KeyCode::S) {
        state.selected_cell_i = None;
        activate_save_menu(state);
    } else if is_mouse_button_released(MouseButton::Right) {
        activate_image_selection_menu(state);
    } else if is_menu_closed(state)
        && !is_key_down(KeyCode::LeftShift)
        && !is_key_down(KeyCode::LeftControl)
        && is_mouse_button_released(MouseButton::Left)
    {
        select_image(state);
    } else if is_image_selected(state) {
        if is_key_down(KeyCode::LeftShift) && is_mouse_button_released(MouseButton::Left) {
            merge_cells(state);
        } else if is_key_pressed(KeyCode::S) {
            split_cell(state);
        } else if is_key_down(KeyCode::LeftControl) && is_mouse_button_released(MouseButton::Left) {
            swap_cells(state);
        } else {
            try_process_image_transformation(state);
        }
    }
}

#[derive(FromArgs)]
/// A program for composing calendars out of photos
struct CliArgs {
    /// folder with images for the calendar
    #[argh(positional)]
    images_path: String,

    /// default save folder
    #[argh(positional)]
    save_path: String,
}

struct ProgramState {
    cli_args: CliArgs,
    main_image: RgbaImage,
    image_cells: Vec<ImageCell>,
    chess_pattern_image: RgbaImage,
    filled_white_image: RgbaImage,
    selected_cell_i: Option<usize>,
    menu_closing_time: f64,
    last_fps_output_time: f64,
}

#[macroquad::main("TimeTale")]
async fn main() {
    let args: CliArgs = argh::from_env();

    let image_cells = load_image_cells(&args);
    let mut main_image = RgbaImage::new(WIDTH, HEIGHT);
    for i in 0..X_IMAGES_CNT {
        for j in 0..Y_IMAGES_CNT {
            let color = if (i + j) % 2 == 0 {
                Rgba([200, 200, 200, 255])
            } else {
                Rgba([255, 255, 255, 255])
            };
            for x in ((i as f32 * CELL_WIDTH) as u32)..(((i + 1) as f32 * CELL_WIDTH) as u32) {
                for y in ((j as f32 * CELL_HEIGHT) as u32)..(((j + 1) as f32 * CELL_HEIGHT) as u32) {
                    main_image.put_pixel(x, y, color);
                }
            }
        }
    }
    let mut state = ProgramState {
        cli_args: args,
        chess_pattern_image: main_image.clone(),
        filled_white_image: RgbaImage::from_pixel(WIDTH, HEIGHT, Rgba([255; 4])),
        main_image,
        image_cells,
        selected_cell_i: None,
        menu_closing_time: -100.0,
        last_fps_output_time: get_time(),
    };
    loop {
        if get_time() - state.last_fps_output_time > 0.5 {
            println!("FPS: {}", get_fps());
            state.last_fps_output_time = get_time();
        }

        process_action(&mut state);
        update_main_image(&mut state, FilterType::Triangle);

        let texture = Texture2D::from_rgba8(
            state.main_image.width() as u16,
            state.main_image.height() as u16,
            state.main_image.as_bytes(),
        );
        draw_texture_ex(
            &texture,
            0.0,
            0.0,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(screen_height() * WIDTH as f32 / HEIGHT as f32, screen_height())),
                ..Default::default()
            },
        );
        draw_rectangle(
            0.0,
            0.0,
            screen_width(),
            screen_height() * 0.8 / 30.0,
            color_u8!(250, 20, 20, 35),
        );
        next_frame().await;
    }
}
