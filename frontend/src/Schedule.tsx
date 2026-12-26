import { Checkbox, Form, Input, InputNumber, Radio } from 'antd'
import type { CheckWindow } from './api'

const days = ['周一', '周二', '周三', '周四', '周五', '周六', '周日']
const required = [{ required: true, message: '请填写此项' }]

export function windowLabel(w: CheckWindow) {
  const weekday = w.days.length === 7 ? '每天' : '每' + w.days.map(n => days[n - 1]).join('、')
  return weekday + ' ' + w.start + ' – ' + (w.end < w.start ? '次日 ' : '') + w.end
}

export function Schedule({ interval }: { interval: number }) {
  const form = Form.useFormInstance()
  const timed = Form.useWatch('timed', form)
  const retry = Form.useWatch('retry', form)
  const start = Form.useWatch(['window', 'start'], form)
  const end = Form.useWatch(['window', 'end'], form)
  return (
    <div className="schedule">
      <Form.Item label="检查模式" name="timed">
        <Radio.Group optionType="button" buttonStyle="solid">
          <Radio.Button value={false}>定期检查</Radio.Button>
          <Radio.Button value={true}>指定时段</Radio.Button>
        </Radio.Group>
      </Form.Item>
      <Form.Item hidden={timed} name="interval_minutes" label="检查间隔（分钟）">
        <InputNumber min={1} max={4294967295} precision={0} placeholder={'跟随全局 · ' + interval} />
      </Form.Item>
      {timed && (
        <>
          <Form.Item label="重复周期" name={['window', 'days']}
            rules={[{ type: 'array', required: true, min: 1, message: '请至少选择一天' }]}>
            <Checkbox.Group options={days.map((label, i) => ({ label, value: i + 1 }))} />
          </Form.Item>
          <div className="pair">
            <Form.Item label="开始时间" name={['window', 'start']} rules={required} extra="北京时间">
              <Input type="time" />
            </Form.Item>
            <Form.Item label="结束时间" name={['window', 'end']} dependencies={[['window', 'start']]}
              extra={end && start && end < start ? '次日结束' : undefined}
              rules={[...required, ({ getFieldValue }) => ({
                validator: (_, value) => value && value === getFieldValue(['window', 'start'])
                  ? Promise.reject(new Error('开始与结束时间不能相同')) : Promise.resolve(),
              })]}>
              <Input type="time" />
            </Form.Item>
          </div>
          <Form.Item label="时段内检查间隔（分钟）" name={['window', 'interval_minutes']} rules={required}>
            <InputNumber min={1} max={4294967295} precision={0} />
          </Form.Item>
          <Form.Item label="超时处理" name="retry">
            <Radio.Group>
              <Radio value={false}>结束后停止</Radio>
              <Radio value={true}>低频重试</Radio>
            </Radio.Group>
          </Form.Item>
          {retry && (
            <Form.Item label="重试间隔（分钟）" name={['window', 'retry_minutes']}
              dependencies={[['window', 'interval_minutes']]}
              extra="从时段结束算起，追平后停止。下一时段开始时恢复正常频率。"
              rules={[...required, ({ getFieldValue }) => ({
                validator: (_, value) => value && value <= getFieldValue(['window', 'interval_minutes'])
                  ? Promise.reject(new Error('须大于时段内检查间隔')) : Promise.resolve(),
              })]}>
              <InputNumber min={1} max={4294967295} precision={0} />
            </Form.Item>
          )}
        </>
      )}
    </div>
  )
}
