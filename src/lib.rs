pub mod camera;
pub mod window;
pub mod chunk_mesh;
pub mod gen;
pub mod lua_api;
pub mod pos;
mod worldgen;
mod entity_render;

use std::mem::size_of;
use std::rc::Rc;
use web_time::Instant;
use wgpu::RenderPipeline;
use winit::event::{DeviceEvent, KeyEvent, WindowEvent};
use winit::event::ElementState::Pressed;
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::CursorGrabMode;
use crate::camera::{CameraController, CameraHandle, SpectatorCameraController};
use crate::chunk_mesh::{ChunkList, TextureAtlas};
use crate::pos::{BlockPos, Chunk, ChunkPos, LocalPos};
use crate::window::{App, ModelVertex, Texture, WindowContext};
use common;
use common::pos::Tile;

#[cfg(target_arch="wasm32")]
use wasm_bindgen::prelude::*;
use crate::entity_render::EntityRender;
use crate::lua_api::lua::GameLogic;
use crate::worldgen::LogicChunks;

#[cfg(target_arch="wasm32")]
#[cfg_attr(target_arch="wasm32", wasm_bindgen(start))]
pub async fn run(){
    std::panic::set_hook(Box::new(console_error_panic_hook::hook));
    console_log::init_with_level(log::Level::Warn).expect("Couldn't initialize logger");

    WindowContext::run(State::new).await;
}

pub struct State {
    ctx: Rc<WindowContext>,
    depth_texture: Texture,
    camera: CameraHandle,
    render_pipeline: RenderPipeline,
    chunks: ChunkList,
    controller: SpectatorCameraController,
    atlas: Rc<TextureAtlas>,
    cursor_lock: bool,
    world: LogicChunks,
    logic: &'static GameLogic,
    entities: EntityRender
}


#[no_mangle]
pub extern "C" fn add(a: i32, b: i32) -> i32 {
    a + b
}


impl App for State {
    fn new(ctx: Rc<WindowContext>) -> Self {
        let atlas = Rc::new(TextureAtlas::new(&ctx));
        let depth_texture = Texture::create_depth_texture(&ctx.device, &ctx.config.borrow(), "depth_texture");
        let camera = CameraHandle::new(&ctx);

        let info_bind_group_layout = ctx.bind_group_layout_buffer("mesh_info", &[
            (wgpu::ShaderStages::VERTEX_FRAGMENT, wgpu::BufferBindingType::Uniform)
        ]);

        let render_pipeline_layout = ctx.pipeline_layout(&[
            Some(&camera.camera_bind_group_layout),
            Some(&info_bind_group_layout),
            Some(&atlas.layout),
        ]);

        let render_pipeline = ctx.render_pipeline(
            "main", &render_pipeline_layout, &[Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<ModelVertex>() as wgpu::BufferAddress,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: ModelVertex::ATTRIBS
            })], include_str!("shader.wgsl")
        );

        let chunks = ChunkList::new(ctx.clone(), atlas.clone(), info_bind_group_layout);

        let logic = Box::new(GameLogic::new());

        State {
            entities: EntityRender::new(ctx.clone()),
            ctx,
            depth_texture,
            camera,
            render_pipeline,
            chunks,
            controller: SpectatorCameraController::new(30.0, 0.4),
            atlas,
            cursor_lock: true,
            world: LogicChunks::new(),
            logic: Box::leak(logic),  // Leaking this means you can pass the &mut self to function in lua since we're borrowing from the universe instead of ourself
        }
    }

    fn handle_window_event(&mut self, event: &WindowEvent) -> bool {
        self.controller.handle_window_event(event);

        if let WindowEvent::KeyboardInput {
            event:
            KeyEvent {
                physical_key: PhysicalKey::Code(key),
                state,
                ..
            },

            ..
        } = event {
            match key {
                KeyCode::Digit1 => self.controller.speed /= 2.0,
                KeyCode::Digit2 => self.controller.speed *= 2.0,
                KeyCode::Tab => if *state == Pressed {
                    self.cursor_lock = !self.cursor_lock;
                    if self.cursor_lock {
                        let _ = self.ctx.window.set_cursor_grab(CursorGrabMode::Locked);
                        self.ctx.window.set_cursor_visible(false);
                    } else {
                        let _ = self.ctx.window.set_cursor_grab(CursorGrabMode::None);
                        self.ctx.window.set_cursor_visible(true);
                    }
                    self.controller.frozen = !self.controller.frozen;
                }
                #[cfg(feature = "profiling")]
                KeyCode::KeyP => if *state == Pressed {
                    self.chunks.log_profile();
                    self.world.log_profile();
                    self.entities.log_profile();
                }
                _ => {  }
            }
        };

        false
    }

    fn handle_device_event(&mut self, event: &DeviceEvent) {
        self.controller.handle_device_event(event);
    }

    fn update(&mut self) {
        let dt = Instant::now() - self.controller.last_update;
        self.controller.update(&self.ctx, &mut self.camera);
        self.logic.run_tick(self, dt);
    }

    fn render(&mut self) -> Result<(), wgpu::CurrentSurfaceTexture> {
        let mut encoder = self.ctx.command_encoder("render");

        let output = self.ctx.surface.get_current_texture();
        let wgpu::CurrentSurfaceTexture::Success(output) = output else {
            return Err(output)
        };
        let view = output.texture.create_view(&wgpu::TextureViewDescriptor::default());

        {
            let mut render_pass = self.ctx.render_pass(&mut encoder, &view, &self.depth_texture.view);
            render_pass.set_pipeline(&self.render_pipeline);

            render_pass.set_bind_group(0, &self.camera.camera_bind_group, &[]);
            render_pass.set_bind_group(2, &self.atlas.bind_group, &[]);
            self.chunks.render(&mut render_pass, BlockPos::vec(self.camera.camera.pos).chunk());
            self.entities.render(&mut render_pass);

        };

        self.ctx.queue.submit([
            encoder.finish()
        ]);

        self.ctx.window.pre_present_notify();
        self.ctx.queue.present(output);

        Ok(())
    }

    fn resize(&mut self, new_size: winit::dpi::PhysicalSize<u32>) {
        if self.ctx.resize(new_size) {
            self.depth_texture = Texture::create_depth_texture(&self.ctx.device, &self.ctx.config.borrow(), "depth_texture");
            self.camera.camera.resize(new_size.width, new_size.height);
        }
    }
}
