# The Vulkan backend

`BackendKind::Vulkan` (and `Auto`, on machines that have it) runs on Vulkan 1.3, loaded at runtime from the system's Vulkan
loader (`libvulkan.so.1`, `vulkan-1.dll`, `libvulkan.dylib`), so a program starts, and reports
`Error::NoBackend`, on machines without one.

## What a device needs

Vulkan 1.3 with dynamic rendering, synchronization2, timeline semaphores, buffer device addresses,
`uniformBufferStandardLayout` and `VK_KHR_push_descriptor`. Among the devices that qualify,
`DeviceOptions::power` and `adapter` choose one, and
[`present`](devices-and-resources.md#the-compositors-gpu) puts the compositor's GPU first. Presentation (`VK_KHR_swapchain` with a Wayland
or Xlib surface) and, with `DeviceOptions::ray_tracing`, ray tracing (`VK_KHR_acceleration_structure`, `VK_KHR_ray_tracing_pipeline`,
`VK_KHR_ray_query`) are used when the device and instance have them, and
`Device::capabilities()` says which.

## How work is synchronized

There is one queue, and every submission signals one timeline semaphore with the next number.
`Submission::wait` waits for its number, and the backend frees a dropped resource only after the
timeline passes the last submission that could have used it. Command pools are reset then and
used again.

Each buffer and texture remembers how it was last used. When a command uses a resource differently
(a shader writes it and a copy reads it, a texture is sampled after being rendered into), the
backend inserts the pipeline barrier and image layout transition in front of that command. Barriers
cannot be placed inside a render pass, so everything the draws of a pass read is synchronized when
the pass begins; shader writes between draws of one pass are not ordered.

`DeviceOptions::validation` turns on the Khronos validation layer with synchronization validation.
`Device::validation_messages()` returns what it reported, which the tests assert is empty.

## Resources

Memory is allocated per resource: `Device` memory is device-local, `Upload` and `Readback` are
host-visible and coherent and stay mapped. A write to device-local memory goes through a staging
buffer and a one-shot copy, so it is safe to call at any time and costs a submit and a wait.

## Shaders and bindings

A pipeline's layout comes from the shader's reflection data: one push-descriptor set holding its
bindings, and one push constant range. `CommandList::bind` stores resources by binding number, and
the descriptors are pushed right before the draw, dispatch or trace that needs them, so there are
no descriptor pools or sets to manage. Every binding the shader declares must be bound.
