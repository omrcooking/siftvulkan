#![allow(missing_docs)]

use siftvulkan::{
    AccessFlags, ApiVersion, AttachmentDesc, Buffer, BufferBarrierDesc, BufferDesc,
    BufferUsageFlags, CommandBufferUsageFlags, CommandPool, CommandPoolCreateFlags,
    DescriptorPool, DescriptorPoolCreateFlags, DescriptorPoolSize, DescriptorSetLayout,
    DescriptorSetLayoutBinding, DescriptorType, Device, DeviceDesc, Entry, Fence, Format,
    Framebuffer, Image, ImageDesc, ImageUsageFlags, ImageViewDesc, Instance, InstanceDesc,
    MemoryPropertyFlags, PipelineLayout, PipelineStageFlags, PushConstantRange, QueueFlags,
    QueueRequest, RenderPass, RenderPassDesc, Sampler, SamplerDesc, Semaphore, ShaderStageFlags,
    SpirvCode, SubmitInfo, VkResultCode, VulkanError, SPIRV_MAGIC,
};

#[test]
fn api_version_roundtrip() {
    let v = ApiVersion::new(1, 3, 275);
    assert_eq!(v.major(), 1);
    assert_eq!(v.minor(), 3);
    assert_eq!(v.patch(), 275);
    assert_eq!(v.to_string(), "1.3.275");
}

#[test]
fn spirv_validation_rejects_malformed_inputs() {
    assert!(matches!(
        SpirvCode::from_bytes(&[]),
        Err(VulkanError::InvalidSpirv { .. })
    ));
    assert!(matches!(
        SpirvCode::from_bytes(&[1, 2, 3]),
        Err(VulkanError::InvalidSpirv { .. })
    ));
    assert!(matches!(
        SpirvCode::from_words(&[SPIRV_MAGIC, 0x0001_0000, 0, 1]),
        Err(VulkanError::InvalidSpirv { .. })
    ));
    assert!(matches!(
        SpirvCode::from_words(&[0xDEAD_BEEF, 0x0001_0000, 0, 1, 0]),
        Err(VulkanError::InvalidSpirv { .. })
    ));

    let valid_words = [SPIRV_MAGIC, 0x0001_0300, 0, 1, 0];
    let code = SpirvCode::from_words(&valid_words).expect("valid SPIR-V header");
    assert_eq!(code.spirv_version(), (1, 3));
    assert_eq!(code.byte_len(), 20);

    let mut bytes = Vec::with_capacity(20);
    for w in valid_words {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    let from_bytes = SpirvCode::from_bytes(&bytes).expect("valid little-endian SPIR-V bytes");
    assert_eq!(from_bytes, code);
}

#[test]
fn flags_and_result_codes() {
    let flags = BufferUsageFlags::TRANSFER_SRC | BufferUsageFlags::TRANSFER_DST;
    assert!(flags.contains(BufferUsageFlags::TRANSFER_SRC));
    assert!(flags.contains(BufferUsageFlags::TRANSFER_DST));
    assert!(!flags.contains(BufferUsageFlags::VERTEX_BUFFER));
    assert!(!flags.is_empty());

    assert!(VkResultCode::SUCCESS.is_success());
    assert!(VkResultCode::SUBOPTIMAL_KHR.is_success());
    assert!(!VkResultCode::ERROR_OUT_OF_DEVICE_MEMORY.is_success());
    assert_eq!(
        VkResultCode::ERROR_OUT_OF_DATE_KHR.name(),
        "VK_ERROR_OUT_OF_DATE_KHR"
    );
}

#[test]
fn live_vulkan_gpu_transfer_and_resources() {
    let Ok(entry) = Entry::load() else {
        eprintln!("Skipping live Vulkan test: system Vulkan loader not available");
        return;
    };

    let loader_ver = entry.instance_version().expect("instance_version");
    assert!(loader_ver >= ApiVersion::V1_0);

    let _layers = entry
        .enumerate_instance_layers()
        .expect("enumerate_instance_layers");
    let _exts = entry
        .enumerate_instance_extensions()
        .expect("enumerate_instance_extensions");

    // Interior NUL string must be rejected cleanly before FFI
    let bad_desc = InstanceDesc::new("bad\0name");
    assert!(matches!(
        Instance::new(&entry, &bad_desc),
        Err(VulkanError::InvalidString { .. })
    ));

    let instance = Instance::new(&entry, &InstanceDesc::new("siftvulkan-test"))
        .expect("create VkInstance");

    let Ok(physical) = instance.select_best_physical_device() else {
        eprintln!("Skipping live GPU test: no physical device found");
        return;
    };
    assert!(!physical.info().name.is_empty());

    let qf = physical
        .find_queue_family(QueueFlags::GRAPHICS)
        .or_else(|| physical.find_queue_family(QueueFlags::TRANSFER))
        .expect("at least one graphics or transfer queue family");

    // Invalid priority must be rejected
    let bad_dev_desc = DeviceDesc {
        queues: vec![QueueRequest {
            family_index: qf,
            priorities: vec![1.5],
        }],
        ..DeviceDesc::default()
    };
    assert!(matches!(
        Device::new(&physical, &bad_dev_desc),
        Err(VulkanError::InvalidParameter { .. })
    ));

    let device = Device::new(&physical, &DeviceDesc::single_queue(qf)).expect("create VkDevice");
    let mut queue = device.get_queue(qf, 0).expect("get queue 0");

    // 1. Host-visible staging buffer -> device-local GPU buffer -> readback buffer
    let payload: Vec<u8> = (0u8..=255).collect();
    let src_buf = Buffer::new(&device, &BufferDesc::staging(256)).expect("src staging buffer");
    let gpu_buf = Buffer::new(
        &device,
        &BufferDesc::new(
            256,
            BufferUsageFlags::TRANSFER_SRC | BufferUsageFlags::TRANSFER_DST,
            MemoryPropertyFlags::DEVICE_LOCAL,
        ),
    )
    .expect("device-local buffer");
    let dst_buf = Buffer::new(
        &device,
        &BufferDesc::new(
            256,
            BufferUsageFlags::TRANSFER_DST,
            MemoryPropertyFlags::HOST_VISIBLE | MemoryPropertyFlags::HOST_COHERENT,
        ),
    )
    .expect("readback buffer");

    // Double-mapping must be rejected safely
    {
        let _m1 = src_buf.map().expect("first map succeeds");
        assert!(matches!(
            src_buf.map_mut(),
            Err(VulkanError::InvalidState { .. })
        ));
    }

    // Out-of-bounds & overflow checks
    assert!(matches!(
        src_buf.write_bytes(250, &[0u8; 16]),
        Err(VulkanError::OutOfBounds { .. })
    ));
    assert!(matches!(
        src_buf.map_range(u64::MAX, 16),
        Err(VulkanError::IntegerOverflow { .. })
    ));

    src_buf.write_bytes(0, &payload).expect("write payload");

    let mut pool = CommandPool::new(&device, qf, CommandPoolCreateFlags::RESET_COMMAND_BUFFER)
        .expect("create CommandPool");
    let mut cmd = pool.allocate_primary().expect("allocate CommandBuffer");
    {
        let mut rec = cmd
            .begin(CommandBufferUsageFlags::ONE_TIME_SUBMIT)
            .expect("begin recording");
        // Out-of-bounds copy must be rejected
        assert!(matches!(
            rec.copy_buffer(&src_buf, &gpu_buf, 0, 0, 512),
            Err(VulkanError::OutOfBounds { .. })
        ));
        rec.copy_buffer(&src_buf, &gpu_buf, 0, 0, 256)
            .expect("copy src -> gpu");
        rec.buffer_barrier(
            PipelineStageFlags::TRANSFER,
            PipelineStageFlags::TRANSFER,
            &gpu_buf,
            BufferBarrierDesc {
                src_access: AccessFlags::TRANSFER_WRITE,
                dst_access: AccessFlags::TRANSFER_READ,
                offset: 0,
                size: 256,
            },
        )
        .expect("transfer barrier on gpu_buf");
        rec.copy_buffer(&gpu_buf, &dst_buf, 0, 0, 256)
            .expect("copy gpu -> dst");
        rec.finish().expect("finish recording");
    }

    let mut fence = Fence::new(&device, false).expect("create Fence");
    let _sem = Semaphore::new(&device).expect("create Semaphore");
    queue
        .submit(&SubmitInfo::command_buffers(&[&cmd]), Some(&fence))
        .expect("submit command buffer");
    fence.wait_forever().expect("wait fence");
    assert!(fence.is_signaled().expect("fence status"));
    fence.reset().expect("reset fence");

    let mut readback = vec![0u8; 256];
    dst_buf
        .read_bytes(0, &mut readback)
        .expect("readback bytes");
    assert_eq!(readback, payload, "GPU round-trip copy must match payload");

    // 2. Image, ImageView, Sampler, RenderPass, Framebuffer
    let img = Image::new(
        &device,
        &ImageDesc::texture_2d(
            64,
            64,
            Format::R8G8B8A8Unorm,
            ImageUsageFlags::COLOR_ATTACHMENT | ImageUsageFlags::SAMPLED,
        ),
    )
    .expect("create 2D Image");
    let view = img
        .create_view(&ImageViewDesc::color_2d(Format::R8G8B8A8Unorm))
        .expect("create ImageView");
    let _sampler = Sampler::new(&device, &SamplerDesc::default()).expect("create Sampler");

    let render_pass = RenderPass::new(
        &device,
        &RenderPassDesc::single_color(AttachmentDesc::color_offscreen(Format::R8G8B8A8Unorm)),
    )
    .expect("create RenderPass");
    let _fb = Framebuffer::new(&device, &render_pass, &[&view], 64, 64, 1)
        .expect("create Framebuffer");

    // 3. Descriptors & PipelineLayout (including alignment validation)
    let set_layout = DescriptorSetLayout::new(
        &device,
        &[DescriptorSetLayoutBinding {
            binding: 0,
            descriptor_type: DescriptorType::UniformBuffer,
            descriptor_count: 1,
            stage_flags: ShaderStageFlags::VERTEX,
        }],
    )
    .expect("create DescriptorSetLayout");

    let mut desc_pool = DescriptorPool::new(
        &device,
        4,
        &[DescriptorPoolSize {
            descriptor_type: DescriptorType::UniformBuffer,
            count: 4,
        }],
        DescriptorPoolCreateFlags::EMPTY,
    )
    .expect("create DescriptorPool");

    let mut set = desc_pool
        .allocate(&set_layout)
        .expect("allocate DescriptorSet");
    let ubo = Buffer::new(&device, &BufferDesc::uniform(64)).expect("create UBO");
    set.write_buffer(0, DescriptorType::UniformBuffer, &ubo, 0, 64)
        .expect("write UBO descriptor");

    // Misaligned push constant must be rejected
    assert!(matches!(
        PipelineLayout::new(
            &device,
            &[&set_layout],
            &[PushConstantRange {
                stages: ShaderStageFlags::VERTEX,
                offset: 2,
                size: 4,
            }]
        ),
        Err(VulkanError::InvalidAlignment { .. })
    ));

    let _layout = PipelineLayout::new(
        &device,
        &[&set_layout],
        &[PushConstantRange {
            stages: ShaderStageFlags::VERTEX,
            offset: 0,
            size: 64,
        }],
    )
    .expect("create PipelineLayout");

    device.wait_idle().expect("device wait_idle");
}
