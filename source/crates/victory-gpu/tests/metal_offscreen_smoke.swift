import Foundation
import Metal
import CoreGraphics

func fail(_ message: String, _ code: Int32) -> Never {
    fputs("FAIL: \(message)\n", stderr)
    exit(code)
}

guard let device = MTLCreateSystemDefaultDevice() else {
    fail("no default Metal device", 1)
}
guard let queue = device.makeCommandQueue() else {
    fail("could not create command queue", 2)
}

let shader = #"""
#include <metal_stdlib>
using namespace metal;

struct VertexOut {
    float4 position [[position]];
};

vertex VertexOut vertex_main(uint id [[vertex_id]]) {
    constexpr float2 positions[3] = {
        float2(-1.0, -1.0),
        float2(3.0, -1.0),
        float2(-1.0, 3.0)
    };
    VertexOut out;
    out.position = float4(positions[id], 0.0, 1.0);
    return out;
}

fragment float4 fragment_main() {
    return float4(1.0, 0.0, 0.0, 1.0);
}
"""#

guard let library = try? device.makeLibrary(source: shader, options: nil) else {
    fail("Metal shader compilation failed", 3)
}
guard let vertex = library.makeFunction(name: "vertex_main"),
      let fragment = library.makeFunction(name: "fragment_main") else {
    fail("shader entry point missing", 4)
}

let pipelineDescriptor = MTLRenderPipelineDescriptor()
pipelineDescriptor.vertexFunction = vertex
pipelineDescriptor.fragmentFunction = fragment
pipelineDescriptor.colorAttachments[0].pixelFormat = .rgba8Unorm
guard let pipeline = try? device.makeRenderPipelineState(descriptor: pipelineDescriptor) else {
    fail("render pipeline creation failed", 5)
}

let textureDescriptor = MTLTextureDescriptor.texture2DDescriptor(
    pixelFormat: .rgba8Unorm,
    width: 16,
    height: 16,
    mipmapped: false
)
textureDescriptor.storageMode = .shared
textureDescriptor.usage = .renderTarget
guard let texture = device.makeTexture(descriptor: textureDescriptor) else {
    fail("offscreen texture creation failed", 6)
}

let pass = MTLRenderPassDescriptor()
pass.colorAttachments[0].texture = texture
pass.colorAttachments[0].loadAction = .clear
pass.colorAttachments[0].storeAction = .store
pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 1)

guard let commandBuffer = queue.makeCommandBuffer(),
      let encoder = commandBuffer.makeRenderCommandEncoder(descriptor: pass) else {
    fail("could not create render encoder", 7)
}
encoder.setRenderPipelineState(pipeline)
encoder.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 3)
encoder.endEncoding()

commandBuffer.commit()
commandBuffer.waitUntilCompleted()
guard commandBuffer.status == .completed else {
    fail("GPU command failed: \(String(describing: commandBuffer.error))", 8)
}

var pixels = [UInt8](repeating: 0, count: 16 * 16 * 4)
texture.getBytes(
    &pixels,
    bytesPerRow: 16 * 4,
    from: MTLRegionMake2D(0, 0, 16, 16),
    mipmapLevel: 0
)
let pixelOffset = (8 * 16 + 8) * 4
let centerPixel = Array(pixels[pixelOffset ..< pixelOffset + 4])
guard centerPixel == [255, 0, 0, 255] else {
    fail("unexpected center pixel: \(centerPixel)", 9)
}

print("PASS: \(device.name) compiled MSL, rendered an offscreen triangle, and read back RGBA=\(centerPixel)")

let computeShader = #"""
#include <metal_stdlib>
using namespace metal;

kernel void compute_main(
    device uint *output [[buffer(0)]],
    uint id [[thread_position_in_grid]]
) {
    output[id] = id * 3u + 7u;
}
"""#

guard let computeLibrary = try? device.makeLibrary(source: computeShader, options: nil),
      let computeFunction = computeLibrary.makeFunction(name: "compute_main") else {
    fail("Metal compute shader compilation failed", 10)
}
guard let computePipeline = try? device.makeComputePipelineState(function: computeFunction) else {
    fail("compute pipeline creation failed", 11)
}

let elementCount = 257
let outputLength = elementCount * MemoryLayout<UInt32>.stride
guard let outputBuffer = device.makeBuffer(length: outputLength, options: .storageModeShared) else {
    fail("compute output buffer allocation failed", 12)
}
guard let computeCommandBuffer = queue.makeCommandBuffer(),
      let computeEncoder = computeCommandBuffer.makeComputeCommandEncoder() else {
    fail("could not create compute command encoder", 13)
}
computeEncoder.setComputePipelineState(computePipeline)
computeEncoder.setBuffer(outputBuffer, offset: 0, index: 0)
let threadsPerGroup = min(computePipeline.maxTotalThreadsPerThreadgroup, elementCount)
computeEncoder.dispatchThreads(
    MTLSize(width: elementCount, height: 1, depth: 1),
    threadsPerThreadgroup: MTLSize(width: threadsPerGroup, height: 1, depth: 1)
)
computeEncoder.endEncoding()
computeCommandBuffer.commit()
computeCommandBuffer.waitUntilCompleted()
guard computeCommandBuffer.status == .completed else {
    fail("compute command failed: \(String(describing: computeCommandBuffer.error))", 14)
}

let output = outputBuffer.contents().bindMemory(to: UInt32.self, capacity: elementCount)
for index in 0..<elementCount {
    let expected = UInt32(index) * 3 + 7
    guard output[index] == expected else {
        fail("compute output mismatch at \(index): got \(output[index]), expected \(expected)", 15)
    }
}
print("PASS: \(device.name) compiled MSL compute, dispatched \(elementCount) threads, and verified output")
